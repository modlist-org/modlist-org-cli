use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result, bail};
use reqwest::{Method, header};
use serde_json::{Map, Value};

use crate::api::{Api, ApiError, error_message};
use crate::cli::ApiArgs;
use crate::output::{print, print_bytes, print_value};
use crate::style::clean;

pub fn request(api: &Api, args: &ApiArgs) -> Result<()> {
    let mut url = api.raw_url(&args.endpoint)?;
    let params = params(args)?;
    let method = match &args.method {
        Some(name) => Method::from_bytes(name.to_ascii_uppercase().as_bytes()).context("Invalid --method")?,
        None if params.is_empty() && args.input.is_none() => Method::GET,
        None => Method::POST,
    };
    let in_query = method == Method::GET || method == Method::HEAD;
    if in_query && !params.is_empty() {
        let mut pairs = url.query_pairs_mut();
        for (key, value) in &params {
            let text = value.as_str().map_or_else(|| value.to_string(), str::to_string);
            pairs.append_pair(key, &text);
        }
    }

    let mut request = api.request(method, url);
    if let Some(path) = &args.input {
        request = request.header(header::CONTENT_TYPE, "application/json").body(read_input(path)?);
    } else if !in_query && !params.is_empty() {
        request = request.json(&params);
    }
    let response = api.send(request)?;

    let status = response.status();
    if args.include {
        let mut head = format!("{:?} {status}\n", response.version());
        for (name, value) in response.headers() {
            head.push_str(&format!("{name}: {}\n", clean(&String::from_utf8_lossy(value.as_bytes()))));
        }
        print(&format!("{head}\n"))?;
    }
    let body = response.bytes().context("Cannot read the response")?;
    let json: Option<Value> = serde_json::from_slice(&body).ok();
    match &json {
        // A filter is written for the success shape
        Some(value) => print_value(value, args.jq.as_deref().filter(|_| status.is_success()))?,
        None if args.jq.is_some() && status.is_success() => bail!("--jq: the response is not JSON"),
        None => print_bytes(&body)?,
    }
    if status.is_client_error() || status.is_server_error() {
        return Err(ApiError { status, message: error_message(&json.unwrap_or_default()) }.into());
    }
    Ok(())
}

fn params(args: &ApiArgs) -> Result<Map<String, Value>> {
    let mut params = Map::new();
    let typed = args.fields.iter().map(|field| (field, true));
    let raw = args.raw_fields.iter().map(|field| (field, false));
    for (field, is_typed) in typed.chain(raw) {
        let (key, value) = field.split_once('=').with_context(|| format!("Expected key=value: {field}"))?;
        let value = if is_typed { typed_value(value) } else { value.into() };
        params.insert(key.to_string(), value);
    }
    Ok(params)
}

fn typed_value(text: &str) -> Value {
    match text {
        "true" => true.into(),
        "false" => false.into(),
        "null" => Value::Null,
        _ => text.parse::<i64>().map_or_else(|_| text.into(), Value::from),
    }
}

pub fn read_input(path: &Path) -> Result<Vec<u8>> {
    if path == Path::new("-") {
        let mut body = Vec::new();
        std::io::stdin().read_to_end(&mut body).context("Cannot read standard input")?;
        return Ok(body);
    }
    std::fs::read(path).with_context(|| format!("Cannot read {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_fields() {
        assert_eq!(typed_value("true"), Value::Bool(true));
        assert_eq!(typed_value("12"), Value::from(12));
        assert_eq!(typed_value("1.2.0"), Value::from("1.2.0"));
        assert_eq!(typed_value("null"), Value::Null);
    }
}
