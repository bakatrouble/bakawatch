//! Repository traits: the durable seams handlers program against.
//!
//! One file per repository ([`accounts`], [`audit`], [`identities`],
//! [`rooms`]). Backend
//! impls live with their backends ([`valkey`](crate::valkey),
//! [`sql`](crate::sql)); the trait impls for [`Store`](crate::valkey::Store)
//! must live in this crate, so they sit next to their traits.

pub mod accounts;
pub mod audit;
pub mod identities;
pub mod rooms;
