//! Async AI inference server prober (Ollama, vLLM, llama.cpp / OpenAI-compatible)
//! with per-server exponential backoff so unreachable servers are never hammered.

use lumen_core::{AiServerConfig, AiServerStatus, LoadedModel};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

struct BackoffState {
    failures: u32,
    next_try: Instant,
    last_status: AiServerStatus,
}

pub struct AiProbePool {
    http: reqwest::Client,
    backoff: Mutex<HashMap<String, BackoffState>>,
}

impl AiProbePool {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(3))
            .build()
            .expect("reqwest client");
        Self {
            http,
            backoff: Mutex::new(HashMap::new()),
        }
    }

    pub async fn probe_all(&self, configs: &[AiServerConfig]) -> Vec<AiServerStatus> {
        if configs.is_empty() {
            return Vec::new();
        }
        let mut futs = Vec::with_capacity(configs.len());
        for cfg in configs {
            futs.push(self.probe_one(cfg));
        }
        futures_util::future::join_all(futs).await
    }

    async fn probe_one(&self, cfg: &AiServerConfig) -> AiServerStatus {
        let now = Instant::now();
        {
            let map = self.backoff.lock().expect("backoff lock");
            if let Some(st) = map.get(&cfg.id) {
                if now < st.next_try {
                    return st.last_status.clone();
                }
            }
        }

        let start = Instant::now();
        let base = cfg.url.trim_end_matches('/');
        let res = match cfg.provider.as_str() {
            "ollama" => self.probe_ollama(base).await,
            _ => self.probe_openai(base).await,
        };
        let latency_ms = start.elapsed().as_millis() as u32;

        let status = match res {
            Ok(loaded_models) => {
                let mut map = self.backoff.lock().expect("backoff lock");
                map.remove(&cfg.id);
                AiServerStatus {
                    id: cfg.id.clone(),
                    name: cfg.name.clone(),
                    provider: cfg.provider.clone(),
                    url: cfg.url.clone(),
                    online: true,
                    latency_ms: Some(latency_ms),
                    error: None,
                    loaded_models,
                }
            }
            Err(err) => {
                let st = AiServerStatus {
                    id: cfg.id.clone(),
                    name: cfg.name.clone(),
                    provider: cfg.provider.clone(),
                    url: cfg.url.clone(),
                    online: false,
                    latency_ms: None,
                    error: Some(err.to_string()),
                    loaded_models: Vec::new(),
                };
                let mut map = self.backoff.lock().expect("backoff lock");
                let failures = map.get(&cfg.id).map(|b| b.failures + 1).unwrap_or(1);
                let delay = Duration::from_secs((5_u64 << failures.min(5)).min(180));
                map.insert(
                    cfg.id.clone(),
                    BackoffState {
                        failures,
                        next_try: Instant::now() + delay,
                        last_status: st.clone(),
                    },
                );
                st
            }
        };

        status
    }

    async fn probe_ollama(&self, base: &str) -> anyhow::Result<Vec<LoadedModel>> {
        #[derive(Deserialize)]
        struct PsResp {
            #[serde(default)]
            models: Vec<PsModel>,
        }
        #[derive(Deserialize)]
        struct PsModel {
            name: String,
            size: Option<u64>,
            size_vram: Option<u64>,
            context_length: Option<u64>,
            details: Option<PsDetails>,
        }
        #[derive(Deserialize)]
        struct PsDetails {
            parameter_size: Option<String>,
        }

        let resp: PsResp = self
            .http
            .get(format!("{base}/api/ps"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        Ok(resp
            .models
            .into_iter()
            .map(|m| LoadedModel {
                name: m.name,
                size_mb: m.size.map(|b| (b as f64 / 1_048_576.0) as f32),
                vram_mb: m.size_vram.map(|b| (b as f64 / 1_048_576.0) as f32),
                context_len: m.context_length,
                parameter_size: m.details.and_then(|d| d.parameter_size),
            })
            .collect())
    }

    async fn probe_openai(&self, base: &str) -> anyhow::Result<Vec<LoadedModel>> {
        #[derive(Deserialize)]
        struct ModelsResp {
            #[serde(default)]
            data: Vec<ModelEntry>,
        }
        #[derive(Deserialize)]
        struct ModelEntry {
            id: String,
            meta: Option<ModelMeta>,
        }
        #[derive(Deserialize)]
        struct ModelMeta {
            n_ctx: Option<u64>,
        }

        let resp: ModelsResp = self
            .http
            .get(format!("{base}/v1/models"))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;

        Ok(resp
            .data
            .into_iter()
            .map(|m| LoadedModel {
                name: m.id,
                size_mb: None,
                vram_mb: None,
                context_len: m.meta.and_then(|x| x.n_ctx),
                parameter_size: None,
            })
            .collect())
    }
}
