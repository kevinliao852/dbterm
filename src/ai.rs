use std::{env, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use reqwest::{blocking, redirect};
use serde::Deserialize;
use serde_json::json;

use crate::model::{Engine, Suggestion};

mod sql;
pub use sql::validate;

#[cfg(test)]
mod tests;

pub fn generate(engine: Engine, schema: &str, question: &str) -> Result<Suggestion> {
    let client = Client {
        api_key: env::var("OPENAI_API_KEY").unwrap_or_default(),
        base_url: setting("OPENAI_BASE_URL", "https://api.openai.com/v1"),
        model: setting("OPENAI_MODEL", "gpt-5.5"),
    };
    client.generate(engine, schema, question)
}

fn setting(name: &str, fallback: &str) -> String {
    env::var(name)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| fallback.into())
}

struct Client {
    api_key: String,
    base_url: String,
    model: String,
}

impl Client {
    fn generate(&self, engine: Engine, schema: &str, question: &str) -> Result<Suggestion> {
        let key = self.api_key.trim();
        ensure!(!key.is_empty(), "OPENAI_API_KEY is not set");
        let url = reqwest::Url::parse(&format!(
            "{}/responses",
            self.base_url.trim_end_matches('/')
        ))
        .context("Invalid OPENAI_BASE_URL")?;
        let input = format!(
            "SQL dialect: {}\n\nDatabase schema:\n{schema}\n\nQuestion:\n{question}",
            engine.dialect()
        );
        let body = json!({
            "model": self.model,
            "input": [
                {
                    "role": "developer",
                    "content": "Generate one read-only SELECT query for the supplied database schema. Use only tables and columns in the schema. Do not write data, lock rows, or call functions with side effects."
                },
                {"role": "user", "content": input}
            ],
            "text": {
                "verbosity": "low",
                "format": {
                    "type": "json_schema",
                    "name": "sql_suggestion",
                    "strict": true,
                    "schema": {
                        "type": "object",
                        "additionalProperties": false,
                        "properties": {
                            "sql": {"type": "string"},
                            "explanation": {"type": "string"}
                        },
                        "required": ["sql", "explanation"]
                    }
                }
            }
        });
        let mut client = blocking::Client::builder()
            .timeout(Duration::from_secs(60))
            .redirect(redirect::Policy::none());
        if matches!(url.host_str(), Some("127.0.0.1" | "[::1]" | "localhost")) {
            client = client.no_proxy();
        }
        let response = client
            .build()?
            .post(url)
            .bearer_auth(key)
            .json(&body)
            .send()
            .map_err(reqwest::Error::without_url)
            .context("Failed to reach the OpenAI API")?;
        let status = response.status();
        if !status.is_success() {
            let error = response.json::<serde_json::Value>().unwrap_or_default();
            let message = error["error"]["message"]
                .as_str()
                .unwrap_or("Request failed")
                .replace(key, "[redacted]");
            bail!("OpenAI API error ({status}): {message}");
        }
        response
            .json::<Response>()
            .context("Invalid OpenAI response")?
            .suggestion()
    }
}

#[derive(Deserialize)]
struct Response {
    output: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(default)]
    content: Vec<Content>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Content {
    OutputText {
        text: String,
    },
    Refusal {
        refusal: String,
    },
    #[serde(other)]
    Other,
}

impl Response {
    fn suggestion(self) -> Result<Suggestion> {
        for content in self.output.into_iter().flat_map(|item| item.content) {
            match content {
                Content::OutputText { text } => {
                    let suggestion: Suggestion =
                        serde_json::from_str(&text).context("Invalid SQL suggestion")?;
                    let sql = suggestion.sql.trim();
                    ensure!(!sql.is_empty(), "Model returned an empty SQL query");
                    return Ok(Suggestion {
                        sql: sql.to_owned(),
                        ..suggestion
                    });
                }
                Content::Refusal { refusal } => bail!("{refusal}"),
                Content::Other => {}
            }
        }
        bail!("Model response did not contain SQL")
    }
}
