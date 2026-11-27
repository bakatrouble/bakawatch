//! Room-state writes against live Valkey and SQL: a resolver write touches
//! only its item's Valkey key, a removed item leaves no key behind, a
//! missing key reads as pending, a rename moves the item keys, deletes and
//! renames reach the child rows, and the foreign keys hold. Each check runs on
//! an in-memory SQLite database and, when `BAKAWATCH_TEST_POSTGRES_URL` is
//! set, on a scratch Postgres database.

use bakawatch_store::test_helpers::{live_valkey, postgres_test_base_url};

mod durable;
mod items;
mod support;

use durable::{
    corrupt_row_policy, durable_update_then_removal, empty_since_is_durable, foreign_keys_hold,
    instants_round_trip, sweep_is_exact_at_subsecond_boundaries,
};
use items::{
    delete_cascades, missing_key_reads_as_resolving, removed_item_leaves_no_key,
    rename_moves_item_keys, resolve_writes_only_the_item_key,
};
use support::fixture;

#[tokio::test]
async fn sqlite_room_state_contracts() {
    let valkey = live_valkey().await;
    resolve_writes_only_the_item_key(&valkey, None).await;
    Box::pin(removed_item_leaves_no_key(&valkey, None)).await;
    missing_key_reads_as_resolving(&valkey, None).await;
    Box::pin(rename_moves_item_keys(&valkey, None)).await;
    delete_cascades(&valkey, None).await;
    empty_since_is_durable(&valkey, None).await;
    instants_round_trip(&valkey, None).await;
    sweep_is_exact_at_subsecond_boundaries(&valkey, None).await;
    corrupt_row_policy(&valkey).await;
    Box::pin(durable_update_then_removal(&valkey, None)).await;
    let (_store, sql) = fixture(&valkey, None).await;
    foreign_keys_hold(&sql).await;
}

#[tokio::test]
async fn postgres_room_state_contracts() {
    let Some(base) = postgres_test_base_url() else {
        eprintln!("SKIP: BAKAWATCH_TEST_POSTGRES_URL unset");
        return;
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let name = format!("bw_room_{}_{nanos:x}", std::process::id());
    let url = bakawatch_store::test_helpers::postgres_scratch_url(&base, &name)
        .await
        .expect("scratch database");
    let valkey = live_valkey().await;
    resolve_writes_only_the_item_key(&valkey, Some(&url)).await;
    Box::pin(removed_item_leaves_no_key(&valkey, Some(&url))).await;
    missing_key_reads_as_resolving(&valkey, Some(&url)).await;
    Box::pin(rename_moves_item_keys(&valkey, Some(&url))).await;
    delete_cascades(&valkey, Some(&url)).await;
    empty_since_is_durable(&valkey, Some(&url)).await;
    instants_round_trip(&valkey, Some(&url)).await;
    sweep_is_exact_at_subsecond_boundaries(&valkey, Some(&url)).await;
    let (_store, sql) = fixture(&valkey, Some(&url)).await;
    foreign_keys_hold(&sql).await;
    bakawatch_store::test_helpers::drop_postgres_scratch(&base, &name).await;
}
