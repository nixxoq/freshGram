use std::collections::BTreeSet;

/// Parsed imports, exports, and optional `freshgram.contributes` custom section from a `.wasm` binary.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WasmInfo {
    pub imports: Vec<(String, String)>,
    pub exports: BTreeSet<String>,
    pub contributes_json: Option<String>,
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn done(&self) -> bool {
        self.pos >= self.data.len()
    }

    fn byte(&mut self) -> Option<u8> {
        let b = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }

    fn leb(&mut self) -> Option<u64> {
        let mut out = 0u64;
        for shift in (0..70).step_by(7) {
            let value = self.byte()?;
            if shift < 64 {
                out |= u64::from(value & 0x7f) << shift;
            }
            if (value & 0x80) == 0 {
                return Some(out);
            }
        }
        None
    }

    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        if count > self.data.len() - self.pos {
            return None;
        }
        let slice = &self.data[self.pos..self.pos + count];
        self.pos += count;
        Some(slice)
    }

    fn name(&mut self) -> Option<String> {
        let len = usize::try_from(self.leb()?).ok()?;
        if len > 1024 {
            return None;
        }
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec()).ok()
    }
}

fn skip_limits(c: &mut Cursor<'_>) -> Option<()> {
    let flags = c.leb()?;
    let _min = c.leb()?;
    if (flags & 1) != 0 {
        let _max = c.leb()?;
    }
    Some(())
}

/// Scans a WebAssembly binary for imports, exports, and the `freshgram.contributes` custom section.
pub fn scan_wasm(module: &[u8]) -> Result<WasmInfo, String> {
    if module.len() < 8 || &module[0..8] != b"\0asm\x01\x00\x00\x00" {
        return Err("not a WebAssembly module".to_string());
    }
    let mut info = WasmInfo::default();
    let mut cursor = Cursor {
        data: &module[8..],
        pos: 0,
    };
    let bad = || "a malformed section".to_string();

    while !cursor.done() {
        let id = cursor.byte().ok_or_else(bad)?;
        let size_u64 = cursor.leb().ok_or_else(bad)?;
        let size = usize::try_from(size_u64).map_err(|_| bad())?;
        let payload = cursor.take(size).ok_or_else(bad)?;

        match id {
            0 => {
                let mut sec = Cursor {
                    data: payload,
                    pos: 0,
                };
                if let Some(name) = sec.name()
                    && name == "freshgram.contributes"
                    && let Ok(text) = std::str::from_utf8(&sec.data[sec.pos..])
                {
                    info.contributes_json = Some(text.to_string());
                }
            }
            2 => {
                let mut sec = Cursor {
                    data: payload,
                    pos: 0,
                };
                let count = sec.leb().ok_or_else(bad)?;
                if count > 100_000 {
                    return Err(bad());
                }
                for _ in 0..count {
                    let module_name = sec.name().ok_or_else(bad)?;
                    let field_name = sec.name().ok_or_else(bad)?;
                    let kind = sec.byte().ok_or_else(bad)?;
                    let ok = match kind {
                        0 => sec.leb().is_some(),
                        1 => sec.byte().is_some() && skip_limits(&mut sec).is_some(),
                        2 => skip_limits(&mut sec).is_some(),
                        3 => sec.byte().is_some() && sec.byte().is_some(),
                        4 => sec.byte().is_some() && sec.leb().is_some(),
                        _ => false,
                    };
                    if !ok {
                        return Err(bad());
                    }
                    info.imports.push((module_name, field_name));
                }
            }
            7 => {
                let mut sec = Cursor {
                    data: payload,
                    pos: 0,
                };
                let count = sec.leb().ok_or_else(bad)?;
                if count > 100_000 {
                    return Err(bad());
                }
                for _ in 0..count {
                    let export_name = sec.name().ok_or_else(bad)?;
                    let _kind = sec.byte().ok_or_else(bad)?;
                    let _index = sec.leb().ok_or_else(bad)?;
                    info.exports.insert(export_name);
                }
            }
            _ => {}
        }
    }
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_built_rust_example_contributes() {
        let wasm = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../plugins_sdk/rust/target/wasm32-unknown-unknown/release/hello.wasm");
        if let Ok(bytes) = std::fs::read(&wasm) {
            let info = scan_wasm(&bytes).unwrap();
            assert!(info.exports.contains("fg_init"));
            assert!(info.exports.contains("fg_on_event"));
            assert!(info.exports.contains("fg_alloc"));
            assert!(info.exports.contains("fg_free"));
            let json = info
                .contributes_json
                .expect("freshgram.contributes section");
            assert!(json.contains("\"hello\""));
            assert!(json.contains("\"settingsPage\":true"));
        }
    }
}
