//! JSON encoding of the records the store keeps in Valkey. Callers pass
//! typed values; the store owns the bytes it writes and reads back.

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::valkey::StoreError;

/// Serialize a record for storage. `code` names the record in the error.
///
/// # Errors
///
/// A serialization failure, as a client-side [`StoreError`].
pub(crate) fn encode<T: Serialize + ?Sized>(
    value: &T,
    code: &'static str,
) -> Result<String, StoreError> {
    serde_json::to_string(value).map_err(|err| StoreError::client_detail(code, err.to_string()))
}

/// Parse a stored record. `code` names the record in the error.
///
/// # Errors
///
/// A value that does not parse as `T`, as a client-side [`StoreError`].
pub(crate) fn decode<T: DeserializeOwned>(raw: &str, code: &'static str) -> Result<T, StoreError> {
    serde_json::from_str(raw).map_err(|err| StoreError::client_detail(code, err.to_string()))
}
