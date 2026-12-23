//! Guards shared by the network-facing hosts (`api` and `native-messaging`).
//!
//! Only the `mcp` entry point installs `file_access::confine_process`, so in the other hosts the
//! engine's `check_read` / `check_write` are no-ops. Commands that take a filesystem path must
//! therefore never be reachable with one from an untrusted peer.

use serde_json::Value;

/// Parameter names that engine commands (or their siblings) interpret as filesystem locations.
const FILESYSTEM_PARAM_KEYS: &[&str] = &[
    "path",
    "file",
    "filename",
    "dir",
    "directory",
    "out",
    "output",
    "model_file",
    "onnx_dir",
];

/// Refuse parameter objects that name a filesystem location.
///
/// Inline alternatives (for example `style.import {"json": ...}`) stay available.
pub(crate) fn reject_filesystem_params(command: &str, params: &Value) -> Result<(), String> {
    let Some(obj) = params.as_object() else {
        return Ok(());
    };
    match FILESYSTEM_PARAM_KEYS.iter().find(|k| obj.contains_key(**k)) {
        Some(key) => Err(format!(
            "`{command}`: parameter `{key}` (filesystem access) is not permitted over this interface; use inline parameters instead"
        )),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::reject_filesystem_params;

    #[test]
    fn rejects_path_like_keys_and_allows_inline_params() {
        assert!(reject_filesystem_params("style.export", &json!({"path": "/tmp/x"})).is_err());
        assert!(reject_filesystem_params("style.import", &json!({"file": "x"})).is_err());
        assert!(reject_filesystem_params("style.import", &json!({"json": "{}"})).is_ok());
        assert!(reject_filesystem_params("doc.get", &json!(null)).is_ok());
    }
}
