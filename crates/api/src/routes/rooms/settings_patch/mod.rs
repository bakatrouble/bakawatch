//! Settings REST mapping: the wire body to the realtime settings patch. The
//! validation and the apply live in `bakawatch_realtime::room::settings`.

use bakawatch_realtime::room::settings::SettingsPatch;
use bakawatch_schema::http::RoomSettingsPatch;

/// The realtime patch for a wire body.
pub(crate) fn into_settings_patch(patch: &RoomSettingsPatch) -> SettingsPatch {
    SettingsPatch {
        join_password: patch.join_password.clone(),
        default_role: patch.default_role,
        youtube_iframe: patch.youtube_iframe,
        display_name: patch.display_name.clone(),
        slug: patch.slug.clone(),
        sponsor_block: patch.sponsor_block.clone(),
    }
}

#[cfg(test)]
mod tests;
