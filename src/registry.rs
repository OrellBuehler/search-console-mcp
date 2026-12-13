use crate::error::Result;
use crate::gsc::client::GscClient;
use crate::gsc::Clock;
use crate::js;
use crate::schema::S;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::future::Future;
use std::ops::Deref;
use std::pin::Pin;
use std::sync::Arc;

#[derive(Clone)]
pub struct WebVitals {
    pub crux: GscClient,
    pub pagespeed: GscClient,
}

pub struct CtxInner {
    pub client: GscClient,
    pub inspection: GscClient,
    pub web_vitals: Option<WebVitals>,
    pub site_url: Option<String>,
    pub clock: Clock,
}

#[derive(Clone)]
pub struct Ctx(Arc<CtxInner>);

impl Ctx {
    pub fn new(inner: CtxInner) -> Self {
        Self(Arc::new(inner))
    }

    pub fn now(&self) -> f64 {
        (self.clock)()
    }
}

impl Deref for Ctx {
    type Target = CtxInner;
    fn deref(&self) -> &CtxInner {
        &self.0
    }
}

#[derive(Clone, Debug, Default)]
pub struct Args(pub Map<String, Value>);

impl Args {
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        self.0.get(key).and_then(Value::as_str)
    }

    pub fn req(&self, key: &str) -> &str {
        self.str(key).unwrap_or("")
    }

    pub fn truthy(&self, key: &str) -> bool {
        js::truthy(self.0.get(key))
    }

    pub fn strings(&self, key: &str) -> Vec<String> {
        self.0
            .get(key)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    }
}

pub type Handler =
    Arc<dyn Fn(Ctx, Args) -> Pin<Box<dyn Future<Output = Result<Value>> + Send>> + Send + Sync>;

pub struct Entry {
    pub name: &'static str,
    pub description: String,
    pub schema: S,
    pub handler: Handler,
}

pub struct Outcome {
    pub text: String,
    pub is_error: bool,
}

pub struct Registry {
    pub ctx: Ctx,
    entries: Vec<Entry>,
    index: HashMap<&'static str, usize>,
}

impl Registry {
    pub fn new(ctx: Ctx) -> Self {
        Self {
            ctx,
            entries: Vec::new(),
            index: HashMap::new(),
        }
    }

    pub fn tool<F, Fut>(
        &mut self,
        name: &'static str,
        description: impl Into<String>,
        schema: S,
        handler: F,
    ) where
        F: Fn(Ctx, Args) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Value>> + Send + 'static,
    {
        assert!(
            !self.index.contains_key(name),
            "Tool {name} is already registered"
        );
        let handler: Handler = Arc::new(move |c, a| Box::pin(handler(c, a)));
        self.index.insert(name, self.entries.len());
        self.entries.push(Entry {
            name,
            description: description.into(),
            schema,
            handler,
        });
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn names(&self) -> Vec<&'static str> {
        self.entries.iter().map(|e| e.name).collect()
    }

    pub fn entry(&self, name: &str) -> Option<&Entry> {
        self.index.get(name).map(|i| &self.entries[*i])
    }

    pub async fn call(&self, name: &str, arguments: Option<Map<String, Value>>) -> Outcome {
        let Some(entry) = self.entry(name) else {
            return Outcome {
                text: format!("MCP error -32602: Tool {name} not found"),
                is_error: true,
            };
        };
        let raw = Value::Object(arguments.unwrap_or_default());
        let args = match entry.schema.parse(Some(&raw)) {
            Ok(Value::Object(m)) => Args(m),
            Ok(_) => Args::default(),
            Err(msg) => {
                return Outcome {
                    text: format!(
                        "MCP error -32602: Input validation error: Invalid arguments for tool {name}: {msg}"
                    ),
                    is_error: true,
                }
            }
        };
        match (entry.handler)(self.ctx.clone(), args).await {
            Ok(Value::String(s)) => Outcome {
                text: s,
                is_error: false,
            },
            Ok(v) => Outcome {
                text: js::stringify(&js::order_keys(v)),
                is_error: false,
            },
            Err(e) => Outcome {
                text: e.to_string(),
                is_error: true,
            },
        }
    }
}
