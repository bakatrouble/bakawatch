//! Repository traits: the durable seams handlers program against.
//!
//! One file per repository ([`accounts`], [`audit`], [`identities`],
//! [`rooms`]). Backend
//! impls live with their backends ([`valkey`](crate::valkey),
//! [`sql`](crate::sql)); the trait impls for [`Store`](crate::valkey::Store)
//! must live in this crate, so they sit next to their traits.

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
