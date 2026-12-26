use std::fmt;

/// Decoding limits enforced on untrusted CBOR frames and guest messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_depth: usize,
    pub max_items: usize,
    pub max_container: usize,
    pub max_string: usize,
    pub max_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_depth: 32,
            max_items: 1 << 16,
            max_container: 1 << 14,
            max_string: 2 << 20,
            max_bytes: 128 << 20,
        }
    }
}

/// Strict CBOR value matching the freshGram wire protocol.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Bytes(Vec<u8>),
    Text(String),
    Array(Vec<Value>),
    Map(Vec<(String, Value)>),
}

/// Strict CBOR decoding error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    Truncated,
    Malformed,
    Unsupported,
    TooDeep,
    TooManyItems,
    TooLarge,
    IntRange,
    BadUtf8,
    KeyNotText,
    TrailingData,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CBOR decode error: {self:?}")
    }
}

impl std::error::Error for DecodeError {}

impl Value {
    #[must_use]
    pub fn find(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    #[must_use]
    pub fn find_mut(&mut self, key: &str) -> Option<&mut Self> {
        match self {
            Self::Map(entries) => entries.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(v) => Some(*v),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Self::Int(v) => Some(*v),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_float(&self) -> Option<f64> {
        match self {
            Self::Float(v) => Some(*v),
            Self::Int(v) => Some(*v as f64),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Bytes(v) => Some(v),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(v) => Some(v),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_array(&self) -> Option<&[Self]> {
        match self {
            Self::Array(v) => Some(v),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_map(&self) -> Option<&[(String, Self)]> {
        match self {
            Self::Map(v) => Some(v),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_map_mut(&mut self) -> Option<&mut Vec<(String, Self)>> {
        match self {
            Self::Map(v) => Some(v),
            _ => None,
        }
    }

    #[must_use]
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }
}

/// Encodes `value` into definite-length CBOR bytes with a default depth limit of 32.
#[must_use]
pub fn encode(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    let _ = encode_into(value, &mut out, 0, 32);
    out
}

/// Encodes `value` into `out`, returning `false` if nesting exceeds `max_depth`.
pub fn encode_with_depth(value: &Value, out: &mut Vec<u8>, max_depth: usize) -> bool {
    encode_into(value, out, 0, max_depth)
}

/// Decodes a single CBOR value enforcing `limits` and rejecting trailing bytes.
pub fn decode(data: &[u8], limits: Limits) -> Result<Value, DecodeError> {
    let mut reader = Reader {
        data,
        pos: 0,
        items: 0,
        limits,
    };
    let value = reader.item(0)?;
    if reader.pos != data.len() {
        return Err(DecodeError::TrailingData);
    }
    Ok(value)
}

fn put_head(out: &mut Vec<u8>, major: u8, argument: u64) {
    let lead = major << 5;
    if argument < 24 {
        out.push(lead | argument as u8);
    } else if argument <= 0xff {
        out.push(lead | 24);
        out.push(argument as u8);
    } else if argument <= 0xffff {
        out.push(lead | 25);
        out.extend_from_slice(&(argument as u16).to_be_bytes());
    } else if argument <= 0xffff_ffff {
        out.push(lead | 26);
        out.extend_from_slice(&(argument as u32).to_be_bytes());
    } else {
        out.push(lead | 27);
        out.extend_from_slice(&argument.to_be_bytes());
    }
}

fn encode_into(value: &Value, out: &mut Vec<u8>, depth: usize, max_depth: usize) -> bool {
    if depth > max_depth {
        return false;
    }
    match value {
        Value::Null => out.push(0xf6),
        Value::Bool(flag) => out.push(if *flag { 0xf5 } else { 0xf4 }),
        Value::Int(n) if *n >= 0 => put_head(out, 0, *n as u64),
        Value::Int(n) => put_head(out, 1, (-1 - *n) as u64),
        Value::Float(f) => {
            out.push(0xfb);
            out.extend_from_slice(&f.to_be_bytes());
        }
        Value::Bytes(bytes) => {
            put_head(out, 2, bytes.len() as u64);
            out.extend_from_slice(bytes);
        }
        Value::Text(text) => {
            put_head(out, 3, text.len() as u64);
            out.extend_from_slice(text.as_bytes());
        }
        Value::Array(items) => {
            put_head(out, 4, items.len() as u64);
            for item in items {
                if !encode_into(item, out, depth + 1, max_depth) {
                    return false;
                }
            }
        }
        Value::Map(entries) => {
            put_head(out, 5, entries.len() as u64);
            for (k, v) in entries {
                put_head(out, 3, k.len() as u64);
                out.extend_from_slice(k.as_bytes());
                if !encode_into(v, out, depth + 1, max_depth) {
                    return false;
                }
            }
        }
    }
    true
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    items: usize,
    limits: Limits,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], DecodeError> {
        if self.data.len() - self.pos < count {
            return Err(DecodeError::Truncated);
        }
        let slice = &self.data[self.pos..self.pos + count];
        self.pos += count;
        Ok(slice)
    }

    fn head(&mut self) -> Result<(u8, u8, u64), DecodeError> {
        let initial = self.take(1)?[0];
        let (major, info) = (initial >> 5, initial & 31);
        if info < 24 {
            return Ok((major, info, u64::from(info)));
        } else if info > 27 {
            return Ok((major, info, 0));
        }
        let mut arg = 0u64;
        for byte in self.take(1 << (info - 24))? {
            arg = (arg << 8) | u64::from(*byte);
        }
        Ok((major, info, arg))
    }

    fn length(&self, info: u8, arg: u64) -> Result<usize, DecodeError> {
        if info > 27 {
            return Err(if info == 31 {
                DecodeError::Unsupported
            } else {
                DecodeError::Malformed
            });
        }
        usize::try_from(arg).map_err(|_| DecodeError::Truncated)
    }

    fn item(&mut self, depth: usize) -> Result<Value, DecodeError> {
        if depth > self.limits.max_depth {
            return Err(DecodeError::TooDeep);
        }
        self.items += 1;
        if self.items > self.limits.max_items {
            return Err(DecodeError::TooManyItems);
        }
        let (major, info, arg) = self.head()?;
        if major < 2 && info > 27 {
            return Err(DecodeError::Malformed);
        }
        match major {
            0 => i64::try_from(arg)
                .map(Value::Int)
                .map_err(|_| DecodeError::IntRange),
            1 => i64::try_from(arg)
                .map(|n| Value::Int(-1 - n))
                .map_err(|_| DecodeError::IntRange),
            2 => {
                let len = self.length(info, arg)?;
                if len > self.limits.max_bytes {
                    return Err(DecodeError::TooLarge);
                }
                let bytes = self.take(len)?;
                Ok(Value::Bytes(bytes.to_vec()))
            }
            3 => {
                let len = self.length(info, arg)?;
                if len > self.limits.max_string {
                    return Err(DecodeError::TooLarge);
                }
                let bytes = self.take(len)?;
                String::from_utf8(bytes.to_vec())
                    .map(Value::Text)
                    .map_err(|_| DecodeError::BadUtf8)
            }
            4 => {
                let count = self.length(info, arg)?;
                if count > self.limits.max_container {
                    return Err(DecodeError::TooLarge);
                }
                if count > self.data.len() - self.pos {
                    return Err(DecodeError::Truncated);
                }
                let mut items = Vec::with_capacity(count);
                for _ in 0..count {
                    items.push(self.item(depth + 1)?);
                }
                Ok(Value::Array(items))
            }
            5 => {
                let count = self.length(info, arg)?;
                if count > self.limits.max_container {
                    return Err(DecodeError::TooLarge);
                }
                if count > (self.data.len() - self.pos) / 2 {
                    return Err(DecodeError::Truncated);
                }
                let mut entries = Vec::with_capacity(count);
                for _ in 0..count {
                    match self.item(depth + 1)? {
                        Value::Text(key) => entries.push((key, self.item(depth + 1)?)),
                        _ => return Err(DecodeError::KeyNotText),
                    }
                }
                Ok(Value::Map(entries))
            }
            6 => Err(DecodeError::Unsupported),
            _ => match info {
                20 => Ok(Value::Bool(false)),
                21 => Ok(Value::Bool(true)),
                22 => Ok(Value::Null),
                25 => Ok(Value::Float(half_to_f64(arg as u16))),
                26 => Ok(Value::Float(f64::from(f32::from_bits(arg as u32)))),
                27 => Ok(Value::Float(f64::from_bits(arg))),
                _ => Err(DecodeError::Unsupported),
            },
        }
    }
}

fn half_to_f64(bits: u16) -> f64 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = i32::from((bits >> 10) & 31);
    let frac = f64::from(bits & 1023);
    sign * match exp {
        0 => frac * 2f64.powi(-24),
        31 if frac == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        _ => (1.0 + frac / 1024.0) * 2f64.powi(exp - 15),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_values_and_enforces_limits() {
        let value = Value::Map(vec![
            ("t".to_string(), Value::Text("hello".to_string())),
            ("n".to_string(), Value::Int(-100)),
            ("b".to_string(), Value::Bytes(vec![1, 2, 3])),
            (
                "a".to_string(),
                Value::Array(vec![Value::Bool(true), Value::Null]),
            ),
        ]);
        let bytes = encode(&value);
        assert_eq!(decode(&bytes, Limits::default()), Ok(value));
        assert_eq!(
            decode(&[0x9f, 0xff], Limits::default()),
            Err(DecodeError::Unsupported)
        );
        assert_eq!(
            decode(&[0xa1, 0x01, 0x01], Limits::default()),
            Err(DecodeError::KeyNotText)
        );
        assert_eq!(
            decode(&[0x00, 0x00], Limits::default()),
            Err(DecodeError::TrailingData)
        );
    }
}
