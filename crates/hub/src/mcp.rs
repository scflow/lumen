//! In-process read-only MCP Server (Streamable HTTP JSON-RPC 2.0 on `/mcp`).
//!
//! Runs inside the exact same Rust process as Hub, reading directly from `Arc<AppState>`
//! in-memory ring buffers — zero second runtime, zero localhost HTTP hop.

use crate::AppState;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Json, Router};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Deserialize)]
struct RpcRequest {
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/mcp", post(handle_rpc))
        .with_state(state)
}

async fn handle_rpc(
    State(state): State<Arc<AppState>>,
    Json(req): Json<RpcRequest>,
) -> impl IntoResponse {
    let _ = req.jsonrpc;
    if req.method == "notifications/initialized" || req.id.is_none() {
        return StatusCode::ACCEPTED.into_response();
    }
    let id = req.id.unwrap_or(Value::Null);

    let result = match req.method.as_str() {
        "initialize" => Ok(json!({
            "protocolVersion": "2025-03-26",
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": "lumen-mcp",
                "version": lumen_core::VERSION
            }
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({
            "tools": [
                {
                    "name": "get_fleet_overview",
                    "description": "List all monitored homelab hosts with live CPU, RAM, GPU, Disk I/O, and container summaries.",
                    "inputSchema": { "type": "object", "properties": {} }
                },
                {
                    "name": "get_host_snapshot",
                    "description": "Get the full live telemetry snapshot for a specific host (defaults to 'local').",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "host_id": { "type": "string", "description": "Host ID, e.g. 'local'" }
                        }
                    }
                },
                {
                    "name": "get_gpu_status",
                    "description": "Get GPU devices, Windows adapter inventory, and NVML or Linux sysfs readings for power state, clocks, utilization and VRAM where available.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "host_id": { "type": "string", "default": "local" }
                        }
                    }
                },
                {
                    "name": "get_containers",
                    "description": "List Docker containers and health states for a host.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "host_id": { "type": "string", "default": "local" }
                        }
                    }
                },
                {
                    "name": "get_disk_io",
                    "description": "Get live per-device disk throughput, utilization, and latency for a host.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "host_id": { "type": "string", "default": "local" }
                        }
                    }
                }
            ]
        })),
        "tools/call" => call_tool(&state, &req.params),
        other => Err((-32601, format!("Method not found: {other}"))),
    };

    let body = match result {
        Ok(res) => json!({ "jsonrpc": "2.0", "id": id, "result": res }),
        Err((code, msg)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": msg }
        }),
    };
    (StatusCode::OK, Json(body)).into_response()
}

fn call_tool(state: &AppState, params: &Value) -> Result<Value, (i32, String)> {
    let name = params
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or((-32602, "Missing tool name".to_string()))?;
    let args = params.get("arguments").cloned().unwrap_or(json!({}));
    let host_id = args
        .get("host_id")
        .and_then(|v| v.as_str())
        .unwrap_or("local");

    let payload = match name {
        "get_fleet_overview" => {
            let hosts = state.ring.fleet_summaries(Utc::now().timestamp_millis());
            json!({ "version": lumen_core::VERSION, "hosts": hosts })
        }
        "get_host_snapshot" => match state.ring.latest(host_id) {
            Some(snap) => serde_json::to_value(snap).unwrap_or(Value::Null),
            None => return Err((-32004, format!("Host '{host_id}' has no telemetry yet"))),
        },
        "get_gpu_status" => match state.ring.latest(host_id) {
            Some(snap) => json!({
                "host_id": host_id, "gpus": snap.gpus, "gpu_fallback": snap.gpu_fallback,
                "platform_gpus": snap.platform_gpus,
            }),
            None => return Err((-32004, format!("Host '{host_id}' not found"))),
        },
        "get_containers" => match state.ring.latest(host_id) {
            Some(snap) => json!({ "host_id": host_id, "docker": snap.docker }),
            None => return Err((-32004, format!("Host '{host_id}' not found"))),
        },
        "get_disk_io" => match state.ring.latest(host_id) {
            Some(snap) => json!({ "host_id": host_id, "disk_io": snap.disk_io }),
            None => return Err((-32004, format!("Host '{host_id}' not found"))),
        },
        other => return Err((-32602, format!("Unknown tool: {other}"))),
    };

    Ok(json!({
        "content": [{
            "type": "text",
            "text": serde_json::to_string_pretty(&payload).unwrap_or_default()
        }]
    }))
}
