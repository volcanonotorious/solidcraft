//! A design keeps named versions of itself (`design_versions`, #7733): each has `name`, `note`
//! (left out when empty), `made` (seconds since 1970), `next_id` and `parts`, the parts of the
//! container a save would have written then, each naming the part of this container that holds its
//! content (`blobs/<sha256>.<extension>`). Content that several versions, or a version and the
//! design, share is in the file once. An older design has none and opens unchanged. The last
//! release warns about the newer format number, opens the design as it is now, and keeps the
//! versions and their parts when it saves.
