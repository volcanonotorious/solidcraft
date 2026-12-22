//! The Move feature: bodies moved in place, or copies of them, each a body of its own or a tool
//! that joins, cuts or intersects other bodies, as an extrusion's operation does (#24379).

use super::*;

/// Evaluate Move `f` on `st`.
///
/// # Errors
/// An unknown body, a motion that is not finite or a frame out of range; and for copies with an
/// operation, a copied body that is no closed solid, no body to change, or the kernel's refusal.
pub(super) fn evaluate(doc: &Document, vals: &BTreeMap<String, Value>, f: &Feature, st: &mut ModelState, warning: &mut Option<String>) -> Result<()> {
    let FeatureKind::Move { bodies, body_features, copy, operation, .. } = &f.kind else { return Err(DocError::Invalid("not a move".into())) };
    if operation.is_new_body() {
        return place(doc, vals, f, st, warning, None);
    }
    if !*copy {
        return Err(DocError::Invalid(
            "a move joins, cuts or intersects only with copies: turn Create Copy on, or use Combine after the move".into(),
        ));
    }
    // The bodies of the features it copies are named in the scope, so that they are spared as the
    // ones named in `bodies` are.
    let named;
    let scope = if body_features.is_empty() {
        f
    } else {
        let sources = resolve_body_inputs(doc, st, f, bodies, body_features, &mut None)?;
        let mut g = f.clone();
        if let FeatureKind::Move { bodies, .. } = &mut g.kind {
            *bodies = sources;
        }
        named = g;
        &named
    };
    // With no other body to join, the copies stay bodies of their own, named as copies are.
    if *operation == Operation::Join && boolean_targets(doc, st, scope, &[], false)?.is_empty() {
        place(doc, vals, f, st, warning, None)?;
        append_warning(
            warning,
            "there is no other body to join, so each copy is a body of its own (pick the copied body itself as a target to join its copy to it)"
                .into(),
        );
        return Ok(());
    }
    let made = tools(doc, vals, f, st, warning)?;
    warn_empty_cut(st, scope, *operation, "a body", warning, |st| apply_traced(doc, st, scope, made, *operation, &[]))
}

/// The copies Move `f` joins, cuts or intersects other bodies with, where it puts them in its
/// component, in the order of the bodies copied.
///
/// # Errors
/// As [`evaluate`]'s, except those of the operation itself.
pub(super) fn tools(
    doc: &Document,
    vals: &BTreeMap<String, Value>,
    f: &Feature,
    st: &ModelState,
    warning: &mut Option<String>,
) -> Result<Vec<Traced>> {
    let FeatureKind::Move { bodies, body_features, operation, .. } = &f.kind else { return Err(DocError::Invalid("not a move".into())) };
    let verb = match operation {
        Operation::Join | Operation::NewBody => "join",
        Operation::Cut => "cut",
        Operation::Intersect => "intersect",
    };
    for name in &resolve_body_inputs(doc, st, f, bodies, body_features, &mut None)? {
        let Some(b) = st.body(name) else { continue };
        if b.body.is_mesh() {
            return Err(DocError::Invalid(format!("`{name}` is a mesh body, so its copies can't {verb}: use Convert Mesh to make it a solid first")));
        }
        if b.is_closed_sheet() {
            return Err(closed_sheet_refusal(name));
        }
        if !b.is_closed() {
            return Err(DocError::Invalid(format!(
                "`{name}` isn't a closed solid (it has open edges), so its copies can't {verb}: close it with Stitch, or Thicken it"
            )));
        }
    }
    let mut made = Vec::new();
    // Placing copies as tools leaves the bodies as they are: the state is a shallow copy.
    place(doc, vals, f, &mut st.clone(), warning, Some(&mut made))?;
    Ok(made)
}

/// The solids a pattern's or mirror's copies of Move `src` change when neither names any: those of
/// `scope` but the bodies `src` copies, which `src` leaves alone too. Nothing when bodies are named,
/// when `src` only moves or copies, or when `scope` holds none of the bodies it copies.
pub(super) fn others_than_copied(doc: &Document, st: &ModelState, src: &Feature, scope: &Feature, targets: &[String]) -> Option<Vec<String>> {
    let FeatureKind::Move { bodies, body_features, operation, .. } = &src.kind else { return None };
    let named: &[String] = if targets.is_empty() { &scope.participants } else { targets };
    if operation.is_new_body() || !matches!(named, [] | [_]) || named.first().is_some_and(|t| t != "*") {
        return None;
    }
    let copied = resolve_body_inputs(doc, st, src, bodies, body_features, &mut None).unwrap_or_else(|_| bodies.clone());
    let spared = |name: &String| copied.iter().any(|b| b.0 == *name);
    let (_, all) = boolean_scope(st, scope, targets);
    if !all.iter().any(spared) {
        return None;
    }
    let solid = |name: &String| st.body(name).is_some_and(|b| !b.body.is_mesh() && b.is_closed());
    Some(all.into_iter().filter(|name| !spared(name) && solid(name)).collect())
}

/// Move `f`'s bodies in place, or place its copies: as new bodies of `st`, or in `tools` when
/// they are to change other bodies.
fn place(
    doc: &Document,
    vals: &BTreeMap<String, Value>,
    f: &Feature,
    st: &mut ModelState,
    warning: &mut Option<String>,
    mut tools: Option<&mut Vec<Traced>>,
) -> Result<()> {
    let FeatureKind::Move { bodies, body_features, copy, copy_frames, carry, leave, .. } = &f.kind else {
        return Err(DocError::Invalid("not a move".into()));
    };
    let resolved_bodies = resolve_body_inputs(doc, st, f, bodies, body_features, warning)?;
    if !body_features.is_empty() && !(doc.occurrences.is_empty() && doc.body_offsets.is_empty()) && resolved_bodies.len() > 1 {
        check_same_body_frame(doc, st, &resolved_bodies, "moved")?;
    }
    let expected_frames = if body_features.is_empty() { resolved_bodies.len() } else { bodies.len() };
    if !copy_frames.is_empty() && (!*copy || copy_frames.len() != expected_frames || copy_frames.iter().any(|m| !crate::valid_transfer_matrix(m))) {
        return Err(DocError::Invalid("invalid Move copy placements".into()));
    }
    let resolved_frames: Vec<Option<Mat>> = if copy_frames.is_empty() {
        Vec::new()
    } else if body_features.is_empty() {
        copy_frames.iter().copied().map(Some).collect()
    } else {
        resolved_bodies.iter().map(|n| bodies.iter().position(|b| b == n).and_then(|j| copy_frames.get(j).copied())).collect()
    };
    // A turn picked on an edge follows the edge where it is now (#17974).
    let (t, origin, axis, ang) = move_motion(doc, vals, st, f, warning)?;
    // With `copy` set, the source body is kept in place and the transform lands on a new
    // body pushed beside it instead of replacing it.
    let base_motion = crate::rigid(t, origin, axis, ang);
    let mut prepped = Vec::with_capacity(resolved_bodies.len());
    let mut prep_err: Option<DocError> = None;
    let mut seen = std::collections::HashSet::with_capacity(resolved_bodies.len());
    let mut unique_targets = true;
    for (output, n) in resolved_bodies.iter().enumerate() {
        match st.bodies.iter().position(|b| &b.name == n) {
            Some(i) => {
                if !seen.insert(i) {
                    unique_targets = false;
                }
                if let Some(mb) = st.bodies.get(i).cloned() {
                    prepped.push((i, output, mb));
                }
            }
            None => {
                prep_err = Some(DocError::Unknown(format!("body `{n}`")));
                break;
            }
        }
    }
    let transform_one = |(_, output, mb): &(usize, usize, ModelBody)| -> Result<(Body, Mat)> {
        let copy_frame = if *copy {
            resolved_frames.get(*output).and_then(|fr| *fr).or_else(|| {
                if !body_features.is_empty() && !(doc.occurrences.is_empty() && doc.body_offsets.is_empty()) {
                    let src_world = body_world(doc, mb);
                    let dst_world = doc.component_transform(f.component);
                    crate::mat_inverse(&dst_world).map(|inv| crate::mat_mul(&inv, &src_world))
                } else {
                    None
                }
            })
        } else {
            None
        };
        if let Some(frame) = copy_frame.filter(|m| !crate::is_identity(m)) {
            if !(t.is_finite() && origin.is_finite() && ang.is_finite()) {
                return Err(kernel::KernelError::Invalid("non-finite transform".into()).into());
            }
            if ang.abs() > 1e-12 && !(axis.is_finite() && cad_geom::vector::length_squared([axis.x, axis.y, axis.z]) > 1e-24) {
                return Err(kernel::KernelError::Invalid("rotation axis".into()).into());
            }
            let motion = crate::mat_mul(&frame, &base_motion);
            return Ok((kernel::transform_matrix(&mb.body, motion)?, motion));
        }
        Ok((kernel::transform(&mb.body, t, origin, axis, ang)?, base_motion))
    };
    // An in-place Move records what it moved, for the copies of earlier features (#32379).
    st.moved.remove(&f.id);
    if !*copy {
        let names = prepped.iter().map(|(_, _, mb)| mb.name.clone()).collect();
        st.moved.insert(f.id, MoveRecord { bodies: names, motion: base_motion });
    }
    if *copy || unique_targets {
        let moved: Vec<Result<(Body, Mat)>> = if prepped.len() > 1 {
            kernel::map_on_threads(&prepped, 16, transform_one)
                .into_iter()
                .map(|r| r.unwrap_or_else(|| Err(DocError::Invalid("move worker failed".into()))))
                .collect()
        } else {
            prepped.iter().map(transform_one).collect()
        };
        for ((i, output, mb), res) in prepped.into_iter().zip(moved) {
            let (nb, motion) = res?;
            if *copy {
                let traced = moved_copy(&mb, nb, 1);
                if let Some(tools) = tools.as_deref_mut() {
                    tools.push(traced);
                    continue;
                }
                let name = copy_body_name(st, f, output, &mb.name);
                copy_sheet(st, &mb.name, &name, &motion);
                let mut copy_mb = ModelBody::traced_new(name, traced, f.id);
                copy_mb.repair_issue = mb.repair_issue.as_ref().map(|issue| retarget_repair_issue(issue, &mb.name, &copy_mb.name));
                st.bodies.push(copy_mb);
            } else if let Some(slot) = st.bodies.get_mut(i) {
                *slot = moved_in_place(&mb, nb, &motion);
            }
        }
    } else {
        // Rare duplicate target without `copy`: apply sequentially so later entries move
        // the updated body.
        for (i, _, _) in prepped {
            let Some(mb) = st.bodies.get(i).cloned() else { continue };
            let nb = kernel::transform(&mb.body, t, origin, axis, ang)?;
            if let Some(slot) = st.bodies.get_mut(i) {
                *slot = moved_in_place(&mb, nb, &base_motion);
            }
        }
    }
    if let Some(e) = prep_err {
        return Err(e);
    }
    if !*copy {
        move_constructions_with(doc, st, &resolved_bodies, &base_motion, carry, leave);
        move_threads(st, &resolved_bodies, &base_motion);
    }
    Ok(())
}
