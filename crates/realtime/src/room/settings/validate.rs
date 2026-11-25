//! Room-settings validation: who may change what, and whether every value is
//! acceptable, both before anything is written; then the in-memory apply.

use crate::room::display_name::set_display_name;
use crate::room::security::{clear_join_password, set_default_role, set_youtube_iframe};
use crate::room::settings::sponsor::set_sponsor_block;
use crate::room::state::now_ms;
use bakawatch_schema::room::caller::Caller;
use bakawatch_schema::room::{OwnerKind, Role, RoomState, SponsorBlockPatch};

use super::{SettingsPatch, SettingsRefusal};

#[allow(
    clippy::option_option,
    reason = "serde three-state fields (absent/null/value); the standard Option<Option<T>> pattern."
)]
#[derive(Clone, Debug, PartialEq)]
pub struct ValidatedPatch {
    pub join_password: Option<Option<String>>,
    pub default_role: Option<Option<Role>>,
    pub youtube_iframe: Option<Option<bool>>,
    pub display_name: Option<Option<String>>,
    pub slug: Option<String>,
    pub sponsor_block: Option<SponsorBlockPatch>,
}

/// Check one resolved caller against every requested field, then validate
/// every value. `Ok` means the patch may apply with nothing persisted yet.
pub fn authorize_and_validate(
    saved: &RoomState,
    actor: &Caller,
    owner: bool,
    admin: bool,
    patch: SettingsPatch,
) -> Result<ValidatedPatch, SettingsRefusal> {
    let role = if owner {
        Role::Owner
    } else {
        saved
            .participants
            .get(actor.user_id())
            .map_or(Role::Guest, |entry| entry.role)
    };
    // Every requested field needs its WS role first, so a refusal changes
    // nothing no matter how many fields were sent.
    if patch.join_password.is_some() && role != Role::Owner {
        return Err(SettingsRefusal::Unauthorized);
    }
    if patch.default_role.is_some() && role != Role::Owner {
        return Err(SettingsRefusal::Unauthorized);
    }
    if patch.youtube_iframe.is_some() && role != Role::Owner && !admin {
        return Err(SettingsRefusal::Unauthorized);
    }
    if patch.display_name.is_some() && !matches!(role, Role::Owner | Role::Moderator) {
        return Err(SettingsRefusal::Unauthorized);
    }
    if patch.sponsor_block.is_some() && role != Role::Owner {
        return Err(SettingsRefusal::Unauthorized);
    }
    if patch.slug.is_some() {
        // Slug changes are owner-only, and only for signed-in
        // account owners — anonymous owners get `unauthorized`.
        if role != Role::Owner
            || !matches!(actor, Caller::Account { .. })
            || saved.owner_kind != OwnerKind::User
        {
            return Err(SettingsRefusal::Unauthorized);
        }
    }
    // Then every value, still before any write.
    if patch
        .join_password
        .as_ref()
        .is_some_and(|password| password.as_deref().is_some_and(str::is_empty))
    {
        return Err(SettingsRefusal::InvalidPayload);
    }
    // `defaultRole` is not tri-state: explicit null is `invalid_payload`,
    // unlike `joinPassword`/`youtubeIframe`/`displayName` where null clears.
    if patch.default_role == Some(None) {
        return Err(SettingsRefusal::InvalidPayload);
    }
    if patch
        .default_role
        .is_some_and(|role| role == Some(Role::Owner))
    {
        return Err(SettingsRefusal::InvalidPayload);
    }
    let slug = match patch.slug.as_deref() {
        None => None,
        Some(raw) => {
            if raw.trim().is_empty() {
                return Err(SettingsRefusal::InvalidPayload);
            }
            match crate::room::lifecycle::slugs::normalize_custom_slug(raw) {
                Ok(normalized) => Some(normalized),
                Err(_) => return Err(SettingsRefusal::SlugInvalid),
            }
        }
    };
    Ok(ValidatedPatch {
        join_password: patch.join_password,
        default_role: patch.default_role,
        youtube_iframe: patch.youtube_iframe,
        display_name: patch.display_name,
        slug,
        sponsor_block: patch.sponsor_block,
    })
}

/// Apply the validated patch to an in-memory copy: password hashing runs
/// off-thread. Pure validators run first
/// (`set_default_role` and `set_display_name` reject without mutating), so
/// a refusal leaves the copy — and the store — untouched.
pub async fn apply_patch(
    state: &mut RoomState,
    patch: &ValidatedPatch,
) -> Result<(), SettingsRefusal> {
    let now = now_ms();
    match &patch.join_password {
        None => {}
        Some(None) => clear_join_password(state, now),
        Some(Some(password)) => {
            crate::identity::argon::set_join_password_async(state, password, now)
                .await
                .map_err(|_| SettingsRefusal::InvalidPayload)?;
        }
    }
    if let Some(Some(role)) = patch.default_role {
        set_default_role(state, role, now).map_err(|_| SettingsRefusal::InvalidPayload)?;
    }
    if let Some(enabled) = patch.youtube_iframe {
        set_youtube_iframe(state, enabled, now);
    }
    if let Some(name) = patch.display_name.as_ref() {
        set_display_name(state, name.as_deref(), now)
            .map_err(|_| SettingsRefusal::InvalidPayload)?;
    }
    if let Some(sponsor) = patch.sponsor_block.as_ref() {
        set_sponsor_block(state, sponsor, now)?;
    }
    Ok(())
}
