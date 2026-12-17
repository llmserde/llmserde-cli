//! Record framing is CLI-owned; acceptance remains core-owned.
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fs::{File, OpenOptions},
    io::{self, BufRead, BufReader, Write},
    path::PathBuf,
};

#[derive(clap::Args)]
pub struct Args {
    #[arg(long, short)]
    file: Option<PathBuf>,
    /// New output file only; defaults to stdout. Existing files are refused.
    #[arg(long, short)]
    output: Option<PathBuf>,
    /// Maximum physical record bytes, excluding LF. Oversize rows are discarded.
    #[arg(long, default_value_t = 1_048_576, value_parser = clap::value_parser!(u64).range(1..=16_777_216))]
    max_record_bytes: u64,
    #[arg(long)]
    repair_truncation: bool,
    #[arg(long)]
    salvage_nested: bool,
    #[arg(long, default_value="reject_ambiguous", value_parser=["reject_ambiguous","first","last"])]
    candidate_selection: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    text: String,
    #[serde(default)]
    id: Option<String>,
}

/// Read/discard through the next LF without allocating more than limit bytes.
fn record(reader: &mut impl BufRead, limit: usize) -> io::Result<Option<(Vec<u8>, bool)>> {
    let mut data = Vec::new();
    let mut oversized = false;
    let mut seen = false;
    loop {
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            return Ok(seen.then_some((data, oversized)));
        }
        seen = true;
        let newline = buf.iter().position(|b| *b == b'\n');
        let count = newline.unwrap_or(buf.len());
        if !oversized {
            if count > limit.saturating_sub(data.len()) {
                oversized = true;
                data.clear();
            } else {
                let needed = data.len() + count;
                if needed > data.capacity() {
                    let capacity = needed.max(data.capacity().saturating_mul(2)).min(limit);
                    data.reserve_exact(capacity - data.len());
                }
                data.extend_from_slice(&buf[..count]);
            }
        }
        reader.consume(count + usize::from(newline.is_some()));
        if newline.is_some() {
            return Ok(Some((data, oversized)));
        }
    }
}

fn process(reader: &mut impl BufRead, writer: &mut impl Write, args: &Args) -> io::Result<bool> {
    let config = llmserde::ParseConfig::new()
        .with_error_input_capture(false)
        .with_json5_fallback(false)
        .with_repair_truncated(args.repair_truncation)
        .with_salvage_nested(args.salvage_nested)
        .with_candidate_selection(match args.candidate_selection.as_str() {
            "first" => llmserde::CandidateSelection::First,
            "last" => llmserde::CandidateSelection::Last,
            _ => llmserde::CandidateSelection::RejectAmbiguous,
        });
    let mut ordinal = 0_u64;
    let mut failed = false;
    while let Some((bytes, oversized)) = record(reader, args.max_record_bytes as usize)? {
        ordinal = ordinal
            .checked_add(1)
            .ok_or_else(|| io::Error::other("record ordinal overflow"))?;
        let decoded = if oversized {
            None
        } else {
            serde_json::from_slice::<Record>(&bytes).ok()
        };
        let row = if let Some(record) = decoded {
            let envelope = match llmserde::parse_with_report::<Value>(&record.text, config.clone())
            {
                Ok(value) => serde_json::to_value(value).map_err(io::Error::other)?,
                Err(error) => {
                    failed = true;
                    serde_json::to_value(error).map_err(io::Error::other)?
                }
            };
            json!({"batch_version":1,"record":ordinal,"id":record.id,"result":envelope})
        } else {
            failed = true;
            json!({"batch_version":1,"record":ordinal,"status":"record_error","error":{"stage":"record","code":if oversized {"record_too_large"} else {"invalid_record"}}})
        };
        serde_json::to_writer(&mut *writer, &row).map_err(io::Error::other)?;
        writer.write_all(b"\n")?;
        writer.flush()?;
    }
    Ok(failed)
}

pub fn run(args: Args) -> i32 {
    let result = (|| -> io::Result<bool> {
        let input: Box<dyn io::Read> = match &args.file {
            Some(p) => Box::new(File::open(p)?),
            None => Box::new(io::stdin()),
        };
        let mut output: Box<dyn Write> = match &args.output {
            Some(p) => Box::new(OpenOptions::new().write(true).create_new(true).open(p)?),
            None => Box::new(io::stdout()),
        };
        process(&mut BufReader::new(input), &mut output, &args)
    })();
    match result {
        Ok(false) => 0,
        Ok(true) => 1,
        Err(e) => {
            crate::diagnostics::emit(format_args!("batch I/O: {e}"));
            3
        }
    }
}
