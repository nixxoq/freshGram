use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use fgpl_cbor::Value;
use fgpl_sys::process::sha256_hex;

pub type PrivateSeed = [u8; 32];
pub type PublicKey = [u8; 32];
pub type SignatureBytes = [u8; 64];

#[must_use]
pub fn base64_encode(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    STANDARD.decode(text.trim()).ok()
}

#[must_use]
pub fn ed25519_public_key(seed: &PrivateSeed) -> PublicKey {
    SigningKey::from_bytes(seed).verifying_key().to_bytes()
}

#[must_use]
pub fn ed25519_sign(seed: &PrivateSeed, message: &[u8]) -> SignatureBytes {
    SigningKey::from_bytes(seed).sign(message).to_bytes()
}

#[must_use]
pub fn ed25519_verify(public_key: &PublicKey, message: &[u8], signature: &SignatureBytes) -> bool {
    let Ok(vk) = VerifyingKey::from_bytes(public_key) else {
        return false;
    };
    let sig = Signature::from_bytes(signature);
    vk.verify(message, &sig).is_ok()
}

#[must_use]
pub fn fingerprint(public_key: &PublicKey) -> String {
    let hex = sha256_hex(public_key);
    hex.chars().take(16).collect()
}

/// Converts a `serde_json::Value` into a `fgpl_cbor::Value`.
#[must_use]
pub fn json_to_cbor(json: &serde_json::Value) -> Value {
    match json {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Value::Int(i)
            } else {
                Value::Float(n.as_f64().unwrap_or(0.0))
            }
        }
        serde_json::Value::String(s) => Value::Text(s.clone()),
        serde_json::Value::Array(items) => Value::Array(items.iter().map(json_to_cbor).collect()),
        serde_json::Value::Object(map) => Value::Map(
            map.iter()
                .map(|(k, v)| (k.clone(), json_to_cbor(v)))
                .collect(),
        ),
    }
}

/// Converts a `fgpl_cbor::Value` into a `serde_json::Value`.
#[must_use]
pub fn cbor_to_json(val: &Value) -> serde_json::Value {
    match val {
        Value::Null => serde_json::Value::Null,
        Value::Bool(b) => serde_json::Value::Bool(*b),
        Value::Int(i) => serde_json::Value::Number((*i).into()),
        Value::Float(f) => serde_json::Number::from_f64(*f)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null),
        Value::Bytes(b) => serde_json::Value::String(base64_encode(b)),
        Value::Text(s) => serde_json::Value::String(s.clone()),
        Value::Array(items) => serde_json::Value::Array(items.iter().map(cbor_to_json).collect()),
        Value::Map(entries) => {
            let mut obj = serde_json::Map::new();
            for (k, v) in entries {
                obj.insert(k.clone(), cbor_to_json(v));
            }
            serde_json::Value::Object(obj)
        }
    }
}

/// Renders deterministic canonical JSON (lexicographically sorted object keys, no extra spaces).
#[must_use]
pub fn canonical_json(val: &Value) -> String {
    let mut out = String::new();
    write_canonical(val, &mut out);
    out
}

fn write_canonical(val: &Value, out: &mut String) {
    match val {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::Float(f) => {
            if f.is_finite() {
                out.push_str(&f.to_string());
            } else {
                out.push_str("null");
            }
        }
        Value::Bytes(b) => {
            let encoded = serde_json::to_string(&base64_encode(b)).unwrap_or_default();
            out.push_str(&encoded);
        }
        Value::Text(s) => {
            let encoded = serde_json::to_string(s).unwrap_or_default();
            out.push_str(&encoded);
        }
        Value::Array(items) => {
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        Value::Map(entries) => {
            let mut sorted: Vec<&(String, Value)> = entries.iter().collect();
            sorted.sort_by(|a, b| a.0.cmp(&b.0));
            out.push('{');
            for (idx, (k, v)) in sorted.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                let key_json = serde_json::to_string(k).unwrap_or_default();
                out.push_str(&key_json);
                out.push(':');
                write_canonical(v, out);
            }
            out.push('}');
        }
    }
}

/// Canonical manifest/index JSON excluding the top-level `"signature"` field.
#[must_use]
pub fn signed_text(document: &Value) -> String {
    let Some(entries) = document.as_map() else {
        return canonical_json(document);
    };
    let filtered: Vec<(String, Value)> = entries
        .iter()
        .filter(|(k, _)| k != "signature")
        .cloned()
        .collect();
    canonical_json(&Value::Map(filtered))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ed25519_sign_and_verify_round_trip() {
        let seed = [7u8; 32];
        let pk = ed25519_public_key(&seed);
        let msg = b"freshgram manifest";
        let sig = ed25519_sign(&seed, msg);
        assert!(ed25519_verify(&pk, msg, &sig));
        assert!(!ed25519_verify(&pk, b"tampered", &sig));
    }
}
