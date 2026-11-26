//! The identifiers this migration uses, one enum per table.

use sea_orm_migration::prelude::*;

#[derive(DeriveIden)]
pub(super) enum Rooms {
    Table,
    Slug,
    OwnerId,
    OwnerKind,
    OwnerUpdatedAt,
    CreatorId,
    CreatorKind,
    YoutubeIframe,
    SponsorBlock,
    DisplayName,
    Permanent,
    JoinPasswordEnabled,
    JoinPasswordUpdatedAt,
    JoinPasswordHash,
    JoinPasswordSalt,
    AdmissionVersion,
    DefaultJoinRole,
    StructuralRevision,
    UpdatedAt,
    StateJson,
}

#[derive(DeriveIden)]
pub(super) enum RoomRoles {
    Table,
    Slug,
    UserId,
    Role,
}

#[derive(DeriveIden)]
pub(super) enum PlaylistItems {
    Table,
    Slug,
    ItemId,
    Position,
    Name,
    SourceKind,
    SourceUrl,
    DurationSeconds,
    DurationMs,
    ThumbnailUrl,
    Author,
    ImportedFromPlaylistId,
    LocalMediaId,
    LocalMimeType,
    LocalSizeBytes,
    LocalOriginUserId,
}

#[derive(DeriveIden)]
pub(super) enum PlaylistItemChapters {
    Table,
    Slug,
    ItemId,
    Ord,
    StartMs,
    EndMs,
    Title,
}

#[derive(DeriveIden)]
pub(super) enum PlaylistItemSponsorSegments {
    Table,
    Slug,
    ItemId,
    Ord,
    StartMs,
    EndMs,
    Category,
    ActionType,
}

#[derive(DeriveIden)]
pub(super) enum Accounts {
    Table,
    Uid,
}

#[derive(DeriveIden)]
pub(super) enum Identities {
    Table,
    Provider,
    Subject,
    Uid,
    CreatedAt,
}

#[derive(DeriveIden)]
pub(super) enum IdentitiesRebuilt {
    Table,
}
