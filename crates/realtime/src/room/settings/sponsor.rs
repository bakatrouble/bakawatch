//! SponsorBlock room settings (SYNC-259): the owner's on/off switch and the
//! per-category modes. A patch names only what it changes; the rest keeps
//! its value, or the default when the room has no settings yet.

use bakawatch_schema::instant::from_unix_millis;
use bakawatch_schema::room::{RoomState, SPONSOR_CATEGORIES, SponsorBlockPatch};

use super::SettingsRefusal;

/// Check every category name, then apply the patch to the room. Nothing
/// changes when a category is unknown.
///
/// # Errors
/// [`SettingsRefusal::InvalidPayload`] for a category the room does not know.
pub fn set_sponsor_block(
    state: &mut RoomState,
    patch: &SponsorBlockPatch,
    now_ms: i64,
) -> Result<(), SettingsRefusal> {
    if patch
        .categories
        .keys()
        .any(|category| !SPONSOR_CATEGORIES.contains(&category.as_str()))
    {
        return Err(SettingsRefusal::InvalidPayload);
    }
    let mut next = state.sponsor_block.clone().unwrap_or_default();
    if let Some(enabled) = patch.enabled {
        next.enabled = enabled;
    }
    for (category, mode) in &patch.categories {
        next.categories.insert(category.clone(), *mode);
    }
    state.sponsor_block = Some(next);
    state.updated_at = from_unix_millis(now_ms);
    Ok(())
}
