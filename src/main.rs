#![forbid(unsafe_code)]
//! sigmaos-efivar — read/write UEFI variables via efivarfs.

use efivar::efivars;
use efivar::{EfiGuid, EfiVariable};
use std::path::PathBuf;
use std::process::exit;

fn opt_value(args: &[String], flag: &str, default: &str) -> String {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].clone())
        .unwrap_or_else(|| default.to_string())
}

fn decode(v: &EfiVariable) -> String {
    // Scalar sizes first — utf16 of 0-3 bytes yields a bogus empty string.
    if v.data.len() == 1 {
        return format!("u8: {}", v.data[0]);
    }
    if v.data.len() == 2 {
        return format!("u16: {}", u16::from_le_bytes([v.data[0], v.data[1]]));
    }
    if v.data.len() == 4 {
        return format!(
            "u32: {}",
            u32::from_le_bytes([v.data[0], v.data[1], v.data[2], v.data[3]])
        );
    }
    let arr = v.as_u16_array();
    if !arr.is_empty() && v.data.len().is_multiple_of(2) && v.data.len() <= 64 {
        return format!("u16[]: {arr:?}");
    }
    if let Some(s) = v.as_utf16() {
        if !s.is_empty() && !s.contains('\0') && s.chars().all(|c| !c.is_control()) {
            return format!("utf16: {s:?}");
        }
    }
    if let Some(s) = v.as_utf8() {
        if !s.is_empty() && s.chars().all(|c| !c.is_control() || c == '\n') {
            return format!("utf8: {s:?}");
        }
    }
    let hex: String = v.data.iter().take(64).map(|b| format!("{b:02x}")).collect();
    format!("hex: {hex}{}", if v.data.len() > 64 { "…" } else { "" })
}

fn attr_str(v: &EfiVariable) -> String {
    let mut s = Vec::new();
    if v.is_nonvolatile() {
        s.push("NV");
    }
    if v.attributes & efivar::attr::BOOTSERVICE_ACCESS != 0 {
        s.push("BS");
    }
    if v.attributes & efivar::attr::RUNTIME_ACCESS != 0 {
        s.push("RT");
    }
    if v.is_readonly() {
        s.push("RO");
    }
    if v.is_append() {
        s.push("APPEND");
    }
    s.join("|")
}

fn usage() -> ! {
    eprintln!("usage: sigmaos-efivar <command> [--dir PATH]");
    eprintln!("commands:");
    eprintln!("  list                     list all variables");
    eprintln!("  get <name> [--guid G]    show one variable (decoded)");
    eprintln!("  set <name> <hex> [--guid G] [--attrs N]   write variable data");
    exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        usage();
    }
    let dir = PathBuf::from(opt_value(&args, "--dir", efivars::DEFAULT_DIR));
    let result: Result<(), String> = (|| {
        match args[0].as_str() {
            "list" => {
                let vars =
                    efivars::read_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                let mut out = std::io::BufWriter::new(std::io::stdout().lock());
                use std::io::Write;
                for v in &vars {
                    let _ = writeln!(
                        out,
                        "{}-{}\t{}\t{} bytes\t{}",
                        v.name,
                        v.guid,
                        attr_str(v),
                        v.data.len(),
                        decode(v)
                    );
                }
            }
            "get" => {
                let name = args.get(1).ok_or("usage: get <name> [--guid G]")?;
                let vars = if let Some(g) = args
                    .windows(2)
                    .find(|w| w[0] == "--guid")
                    .and_then(|w| efivars::parse_guid(&w[1]))
                {
                    efivars::read_one(&dir, name, &g)
                        .map_err(|e| e.to_string())?
                        .into_iter()
                        .collect::<Vec<_>>()
                } else {
                    efivars::find_by_name(&dir, name).map_err(|e| e.to_string())?
                };
                match vars.first() {
                    Some(v) => {
                        println!("{}-{}", v.name, v.guid);
                        println!("attributes: {} (0x{:08x})", attr_str(v), v.attributes);
                        println!("{}", decode(v));
                        if vars.len() > 1 {
                            eprintln!(
                                "note: {} variables named {name} under different GUIDs",
                                vars.len()
                            );
                        }
                    }
                    None => return Err(format!("{name}: not found")),
                }
            }
            "set" => {
                let name = args
                    .get(1)
                    .ok_or("usage: set <name> <hex> [--guid G] [--attrs N]")?;
                let hex = args
                    .get(2)
                    .ok_or("usage: set <name> <hex> [--guid G] [--attrs N]")?;
                let guid = args
                    .windows(2)
                    .find(|w| w[0] == "--guid")
                    .and_then(|w| efivars::parse_guid(&w[1]))
                    .unwrap_or(EfiGuid::GLOBAL);
                let attrs = args
                    .windows(2)
                    .find(|w| w[0] == "--attrs")
                    .and_then(|w| u32::from_str_radix(w[1].trim_start_matches("0x"), 16).ok())
                    .unwrap_or(0x7);
                let clean: String = hex.chars().filter(|c| c.is_ascii_hexdigit()).collect();
                if !clean.len().is_multiple_of(2) {
                    return Err("hex data must have even length".into());
                }
                let mut data = Vec::with_capacity(clean.len() / 2);
                for i in (0..clean.len()).step_by(2) {
                    data.push(u8::from_str_radix(&clean[i..i + 2], 16).map_err(|e| e.to_string())?);
                }
                efivars::write_one(&dir, name, &guid, attrs, &data)
                    .map_err(|e| format!("{}: {e}", dir.display()))?;
                println!("wrote {} bytes to {}-{}", data.len(), name, guid);
            }
            other => return Err(format!("unknown command: {other}")),
        }
        Ok(())
    })();
    match result {
        Ok(()) => {}
        Err(e) => {
            eprintln!("sigmaos-efivar: {e}");
            if e.starts_with("unknown command") {
                usage();
            }
            exit(1);
        }
    }
}
