//! JSON-RPC errors and replies.

use super::*;

/// An answer withheld because of what the person chose, not because it failed.
pub(super) const REFUSED: i64 = -32001;

#[derive(Debug)]
pub(super) struct RequestError {
    pub(super) code: i64,
    pub(super) message: String,
}

impl RequestError {
    pub(super) fn parse_error(message: impl Into<String>) -> Self {
        Self {
            code: -32700,
            message: message.into(),
        }
    }

    pub(super) fn invalid_request(message: impl Into<String>) -> Self {
        Self {
            code: -32600,
            message: message.into(),
        }
    }

    pub(super) fn invalid_params(message: impl Into<String>) -> Self {
        Self {
            code: -32602,
            message: message.into(),
        }
    }

    pub(super) fn method_not_found(message: impl Into<String>) -> Self {
        Self {
            code: -32601,
            message: message.into(),
        }
    }

    pub(super) fn refused(message: impl Into<String>) -> Self {
        Self {
            code: REFUSED,
            message: message.into(),
        }
    }

    pub(super) fn internal(message: impl Into<String>) -> Self {
        Self {
            code: -32603,
            message: message.into(),
        }
    }
}

impl From<CatalogError> for RequestError {
    fn from(error: CatalogError) -> Self {
        Self::internal(error.to_string())
    }
}

pub(super) fn json_rpc_result(id: Value, result: Value) -> Value {
    json!({"jsonrpc":"2.0", "id":id, "result":result})
}

pub(super) fn json_rpc_error(id: Value, error: RequestError) -> Value {
    json!({
        "jsonrpc":"2.0",
        "id":id,
        "error":{"code":error.code,"message":error.message}
    })
}

pub(super) fn write_response(stdout: &mut impl Write, response: Value) -> Result<(), String> {
    serde_json::to_writer(&mut *stdout, &response).map_err(|error| error.to_string())?;
    stdout.write_all(b"\n").map_err(|error| error.to_string())?;
    stdout.flush().map_err(|error| error.to_string())
}
