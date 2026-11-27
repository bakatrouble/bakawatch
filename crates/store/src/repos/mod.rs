//! Repository modules: the storage seams handlers program against.
//!
//! One module per repo, re-exported below as concrete structs with inherent
//! methods (no traits). Each module also owns its area's record types, pure
//! helpers and constants, so no helper bucket sits at the crate root.
//! Backend impls live with their backends ([`valkey`](crate::valkey),
//! [`sql`](crate::sql)); the repos that compose both halves sit here next to
//! `room_record`.

pub mod accounts;
pub mod admin;
pub mod audit;
pub mod identities;
pub mod leases;
pub mod live;
pub mod media;
pub(crate) mod room_record;
pub mod rooms;
pub mod sessions;
pub mod throttles;
pub mod tokens;

pub use accounts::AccountsRepo;
pub use admin::AdminRepo;
pub use audit::AuditRepo;
pub use identities::IdentitiesRepo;
pub use leases::LeasesRepo;
pub use live::LiveRoomsRepo;
pub use media::MediaCacheRepo;
pub use rooms::RoomsRepo;
pub use sessions::SessionsRepo;
pub use throttles::ThrottlesRepo;
pub use tokens::TokensRepo;
