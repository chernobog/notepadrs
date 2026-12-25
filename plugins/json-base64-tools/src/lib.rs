use notepadrs_plugin_sdk::{
    emit_diagnostic, read_input, set_notice, write_output, DIAG_ERROR, DIAG_INFO,
};

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[no_mangle]
pub extern "C" fn cmd_json_validate() -> i32 {
    let input = match read_input() {
        Ok(s) => s,
        Err(code) => return code,
    };
    match serde_json::from_str::<serde_json::Value>(&input) {
        Ok(val) => {
            let kind = match &val {
                serde_json::Value::Object(m) => format!("JSON object ({} key(s))", m.len()),
                serde_json::Value::Array(a) => format!("JSON array ({} item(s))", a.len()),
                serde_json::Value::String(_) => "JSON string".to_owned(),
                serde_json::Value::Number(_) => "JSON number".to_owned(),
                serde_json::Value::Bool(_) => "JSON boolean".to_owned(),
                serde_json::Value::Null => "JSON null".to_owned(),
            };
            let msg = format!("Valid {kind}");
            let _ = emit_diagnostic(DIAG_INFO, 1, 1, &msg);
            let _ = set_notice(&msg);
            0
        }
        Err(e) => {
            let line = e.line().max(1) as u32;
            let col = e.column().max(1) as u32;
            let msg = format!("Invalid JSON: {e}");
            let _ = emit_diagnostic(DIAG_ERROR, line, col, &msg);
            let _ = set_notice(&format!("JSON syntax error at Ln {line}, Col {col}"));
            0
        }
    }
}

#[no_mangle]
pub extern "C" fn cmd_json_pretty() -> i32 {
    let input = match read_input() {
        Ok(s) => s,
        Err(code) => return code,
    };
    match serde_json::from_str::<serde_json::Value>(&input) {
        Ok(val) => match serde_json::to_string_pretty(&val) {
            Ok(pretty) => {
                if let Err(code) = write_output(&pretty) {
                    return code;
                }
                let _ = set_notice("Formatted JSON (2-space indent)");
                0
            }
            Err(e) => {
                let _ = set_notice(&format!("JSON serialize error: {e}"));
                1
            }
        },
        Err(e) => {
            let _ = emit_diagnostic(
                DIAG_ERROR,
                e.line().max(1) as u32,
                e.column().max(1) as u32,
                &format!("Invalid JSON: {e}"),
            );
            let _ = set_notice(&format!("Invalid JSON: {e}"));
            1
        }
    }
}

#[no_mangle]
pub extern "C" fn cmd_json_minify() -> i32 {
    let input = match read_input() {
        Ok(s) => s,
        Err(code) => return code,
    };
    match serde_json::from_str::<serde_json::Value>(&input) {
        Ok(val) => match serde_json::to_string(&val) {
            Ok(minified) => {
                if let Err(code) = write_output(&minified) {
                    return code;
                }
                let _ = set_notice("Minified JSON");
                0
            }
            Err(e) => {
                let _ = set_notice(&format!("JSON serialize error: {e}"));
                1
            }
        },
        Err(e) => {
            let _ = emit_diagnostic(
                DIAG_ERROR,
                e.line().max(1) as u32,
                e.column().max(1) as u32,
                &format!("Invalid JSON: {e}"),
            );
            let _ = set_notice(&format!("Invalid JSON: {e}"));
            1
        }
    }
}

#[no_mangle]
pub extern "C" fn cmd_base64_encode() -> i32 {
    let input = match read_input() {
        Ok(s) => s,
        Err(code) => return code,
    };
    let encoded = base64_encode(input.as_bytes());
    if let Err(code) = write_output(&encoded) {
        return code;
    }
    let _ = set_notice("Base64 encoded");
    0
}

#[no_mangle]
pub extern "C" fn cmd_base64_decode() -> i32 {
    let input = match read_input() {
        Ok(s) => s,
        Err(code) => return code,
    };
    match base64_decode(&input) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => {
                if let Err(code) = write_output(&text) {
                    return code;
                }
                let _ = set_notice("Base64 decoded");
                0
            }
            Err(_) => {
                let _ = set_notice("Decoded Base64 is not valid UTF-8");
                2
            }
        },
        Err(msg) => {
            let _ = set_notice(msg);
            1
        }
    }
}

fn base64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;

        out.push(B64_TABLE[((n >> 18) & 63) as usize] as char);
        out.push(B64_TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64_TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn base64_decode(input: &str) -> Result<Vec<u8>, &'static str> {
    let cleaned: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if cleaned.len() % 4 != 0 {
        return Err("Invalid Base64 length");
    }

    let mut out = Vec::with_capacity((cleaned.len() / 4) * 3);
    for chunk in cleaned.chunks(4) {
        let mut vals = [0u32; 4];
        let mut pad = 0usize;
        for (i, &b) in chunk.iter().enumerate() {
            if b == b'=' {
                pad += 1;
                vals[i] = 0;
            } else {
                vals[i] = decode_b64_byte(b).ok_or("Invalid Base64 character")? as u32;
            }
        }
        let n = (vals[0] << 18) | (vals[1] << 12) | (vals[2] << 6) | vals[3];
        out.push(((n >> 16) & 0xFF) as u8);
        if pad < 2 {
            out.push(((n >> 8) & 0xFF) as u8);
        }
        if pad == 0 {
            out.push((n & 0xFF) as u8);
        }
    }
    Ok(out)
}

fn decode_b64_byte(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}
