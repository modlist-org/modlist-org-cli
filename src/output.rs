//! Writing results: terminal text, tab-separated lines for pipes, and JSON.

use std::io::{self, IsTerminal, Write};

use anyhow::{Result, anyhow, bail};
use jaq_core::load::{Arena, File, Loader};
use jaq_core::{Compiler, Ctx, Vars, data, unwrap_valr};
use jaq_json::{Val, read};
use serde_json::{Map, Value};

use crate::cli::JsonArgs;
use crate::style::clean_line;

pub fn is_terminal() -> bool {
    io::stdout().is_terminal()
}

/// Write to stdout, ending quietly when the reader (`| head`) has gone.
pub fn print(text: &str) -> Result<()> {
    let mut out = anstream::stdout();
    let written = out.write_all(text.as_bytes()).and_then(|()| out.flush());
    ignore_broken_pipe(written)
}

/// The same for bytes that must reach stdout untouched.
pub fn print_bytes(bytes: &[u8]) -> Result<()> {
    let mut out = io::stdout().lock();
    let written = out.write_all(bytes).and_then(|()| out.flush());
    ignore_broken_pipe(written)
}

fn ignore_broken_pipe(result: io::Result<()>) -> Result<()> {
    match result {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(e.into()),
        _ => Ok(()),
    }
}

/// A note beside the result, such as progress.
pub fn note(text: &str) {
    anstream::eprintln!("{text}");
}

/// One tab-separated line.
pub fn tsv(columns: &[&str]) -> String {
    let cells: Vec<String> = columns.iter().map(|c| clean_line(c)).collect();
    cells.join("\t") + "\n"
}

/// Print the fields `--json` asked for, through `--jq` when given.
pub fn print_json(args: &JsonArgs, fields: &[&str], value: Value) -> Result<()> {
    let wanted = args.fields(fields)?;
    let value = match value {
        Value::Array(items) => Value::Array(items.into_iter().map(|item| select(item, &wanted)).collect()),
        item => select(item, &wanted),
    };
    print_value(&value, args.jq.as_deref())
}

pub fn print_value(value: &Value, filter: Option<&str>) -> Result<()> {
    match filter {
        Some(filter) => print_bytes(jq(value, filter)?.as_bytes()),
        None => {
            let pretty = is_terminal();
            let text = if pretty { serde_json::to_string_pretty(value)? } else { value.to_string() };
            print_bytes(format!("{text}\n").as_bytes())
        }
    }
}

fn select(value: Value, wanted: &[String]) -> Value {
    let Value::Object(mut all) = value else { return value };
    let picked: Map<String, Value> =
        wanted.iter().filter_map(|field| all.remove(field).map(|v| (field.clone(), v))).collect();
    Value::Object(picked)
}

/// Run a jq filter; like `jq -r`, strings come out unquoted.
pub fn jq(value: &Value, filter: &str) -> Result<String> {
    let input = read::parse_single(value.to_string().as_bytes()).map_err(|e| anyhow!("{e}"))?;
    let defs = jaq_core::defs().chain(jaq_std::defs()).chain(jaq_json::defs());
    let funs = jaq_core::funs().chain(jaq_std::funs()).chain(jaq_json::funs());
    let arena = Arena::default();
    let modules = Loader::new(defs)
        .load(&arena, File { code: filter, path: () })
        .map_err(|_| anyhow!("Invalid --jq filter: {filter}"))?;
    let compiled =
        Compiler::default().with_funs(funs).compile(modules).map_err(|_| anyhow!("Invalid --jq filter: {filter}"))?;
    let ctx = Ctx::<data::JustLut<Val>>::new(&compiled.lut, Vars::new([]));
    let mut out = String::new();
    for result in compiled.id.run((ctx, input)).map(unwrap_valr) {
        match result {
            Ok(value) => {
                let text = value.to_string();
                out.push_str(&serde_json::from_str::<String>(&text).unwrap_or(text));
                out.push('\n');
            }
            Err(e) => bail!("--jq: {e}"),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn jq_filters() {
        let value = json!([{ "slug": "quartz", "n": 1 }, { "slug": "모드\n", "n": 2 }]);
        assert_eq!(jq(&value, ".[].slug").unwrap(), "quartz\n모드\n\n");
        assert_eq!(jq(&value, "map(.n) | add").unwrap(), "3\n");
        assert_eq!(jq(&value, ".[0]").unwrap(), "{\"slug\":\"quartz\",\"n\":1}\n");
        assert!(jq(&value, ".[").is_err());
        assert!(jq(&value, "nope").is_err());
        assert!(jq(&value, ".slug").is_err());
    }

    #[test]
    fn tsv_cells_hold_no_tabs() {
        assert_eq!(tsv(&["a\tb", "c\nd"]), "a b\tc d\n");
    }
}
