//! Strict RFC 8949 CBOR value model and `serde` codec matching the freshGram host rules.

use crate::error::{Error, ErrorKind};
use serde::de::{self, IntoDeserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{
    self, SerializeMap, SerializeSeq, SerializeStruct, SerializeStructVariant, SerializeTuple,
    SerializeTupleStruct, SerializeTupleVariant,
};
use serde::{Deserialize, Serialize};
use std::fmt;

const MAX_DEPTH: usize = 32;

/// Dynamically typed CBOR value exchanged with the freshGram host.
#[derive(Clone, Debug, Default, PartialEq)]
#[expect(
    clippy::exhaustive_enums,
    reason = "closed CBOR data model supported by host ABI"
)]
pub enum Value {
    /// CBOR null (`0xf6`).
    #[default]
    Null,
    /// CBOR boolean (`0xf4` / `0xf5`).
    Bool(bool),
    /// Signed 64-bit integer.
    Int(i64),
    /// IEEE-754 double-precision floating-point value.
    Float(f64),
    /// Raw byte string (major type 2).
    Bytes(Vec<u8>),
    /// UTF-8 text string (major type 3).
    Text(String),
    /// Ordered sequence of CBOR values (major type 4).
    Array(Vec<Value>),
    /// Text-keyed map preserving insertion order (major type 5).
    Map(Vec<(String, Value)>),
}

/// Strict CBOR decoding failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DecodeError {
    /// Input ended before the value completed.
    Truncated,
    /// Wire bytes violated CBOR framing rules.
    Malformed,
    /// Feature forbidden by the host subset (tags, indefinite lengths, simple values).
    Unsupported,
    /// Nesting exceeded the maximum allowed depth (32).
    TooDeep,
    /// Integer did not fit in `i64`.
    IntRange,
    /// Text string was not valid UTF-8.
    BadUtf8,
    /// Map key was not a UTF-8 text string.
    KeyNotText,
    /// Unconsumed bytes remained after the top-level item.
    TrailingData,
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid CBOR: {self:?}")
    }
}

impl std::error::Error for DecodeError {}

impl Value {
    /// Looks up a text key in a `Value::Map`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Map(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Returns the signed integer if this value is `Value::Int`.
    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(value) => Some(*value),
            _ => None,
        }
    }

    /// Returns a floating-point number for `Value::Float` or `Value::Int`.
    #[must_use]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Float(value) => Some(*value),
            Self::Int(value) => Some(*value as f64),
            _ => None,
        }
    }

    /// Returns the boolean if this value is `Value::Bool`.
    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// Returns the UTF-8 string slice if this value is `Value::Text`.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the byte slice if this value is `Value::Bytes`.
    #[must_use]
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Bytes(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the slice of items if this value is `Value::Array`.
    #[must_use]
    pub fn as_array(&self) -> Option<&[Self]> {
        match self {
            Self::Array(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the map entries if this value is `Value::Map`.
    #[must_use]
    pub fn as_map(&self) -> Option<&[(String, Self)]> {
        match self {
            Self::Map(entries) => Some(entries),
            _ => None,
        }
    }

    /// Returns `true` when this value is `Value::Null`.
    #[must_use]
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    /// Encodes this value into strict definite-length CBOR bytes.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        encode_into(self, &mut out);
        out
    }

    /// Decodes a single CBOR value from `data`, rejecting trailing bytes.
    pub fn decode(data: &[u8]) -> Result<Self, DecodeError> {
        let mut reader = Reader { data, position: 0 };
        let value = reader.item(0)?;
        if reader.position != data.len() {
            return Err(DecodeError::TrailingData);
        }
        Ok(value)
    }
}

/// Serializes any `serde::Serialize` value into a CBOR [`Value`].
pub fn to_value<T: Serialize + ?Sized>(value: &T) -> Result<Value, Error> {
    value
        .serialize(ValueSerializer)
        .map_err(|err| Error::new(ErrorKind::Invalid, err.0))
}

/// Deserializes any `serde::Deserialize` value from a CBOR [`Value`].
pub fn from_value<T: for<'de> Deserialize<'de>>(value: &Value) -> Result<T, Error> {
    T::deserialize(ValueDeserializer(value)).map_err(|err| Error::new(ErrorKind::Transport, err.0))
}

/// Serializes any `serde::Serialize` value directly into CBOR wire bytes.
pub fn to_bytes<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, Error> {
    Ok(to_value(value)?.encode())
}

/// Deserializes any `serde::Deserialize` value directly from CBOR wire bytes.
pub fn from_bytes<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, Error> {
    let val =
        Value::decode(bytes).map_err(|err| Error::new(ErrorKind::Transport, err.to_string()))?;
    from_value(&val)
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

impl From<i32> for Value {
    fn from(value: i32) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<u32> for Value {
    fn from(value: u32) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<f64> for Value {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::Text(value.to_string())
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<Vec<u8>> for Value {
    fn from(value: Vec<u8>) -> Self {
        Self::Bytes(value)
    }
}

impl From<Vec<Value>> for Value {
    fn from(value: Vec<Value>) -> Self {
        Self::Array(value)
    }
}

impl Serialize for Value {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Null => serializer.serialize_unit(),
            Self::Bool(v) => serializer.serialize_bool(*v),
            Self::Int(v) => serializer.serialize_i64(*v),
            Self::Float(v) => serializer.serialize_f64(*v),
            Self::Bytes(b) => serializer.serialize_bytes(b),
            Self::Text(s) => serializer.serialize_str(s),
            Self::Array(items) => {
                let mut seq = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            Self::Map(entries) => {
                let mut map = serializer.serialize_map(Some(entries.len()))?;
                for (k, v) in entries {
                    map.serialize_entry(k, v)?;
                }
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for Value {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ValueVisitor;
        impl<'de> Visitor<'de> for ValueVisitor {
            type Value = Value;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("any valid CBOR value")
            }

            fn visit_unit<E>(self) -> Result<Value, E> {
                Ok(Value::Null)
            }

            fn visit_none<E>(self) -> Result<Value, E> {
                Ok(Value::Null)
            }

            fn visit_some<D: serde::Deserializer<'de>>(
                self,
                deserializer: D,
            ) -> Result<Value, D::Error> {
                Value::deserialize(deserializer)
            }

            fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
                Ok(Value::Bool(v))
            }

            fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
                Ok(Value::Int(v))
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Value, E> {
                i64::try_from(v)
                    .map(Value::Int)
                    .map_err(|_| E::custom("integer out of i64 range"))
            }

            fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
                Ok(Value::Float(v))
            }

            fn visit_str<E>(self, v: &str) -> Result<Value, E> {
                Ok(Value::Text(v.to_string()))
            }

            fn visit_string<E>(self, v: String) -> Result<Value, E> {
                Ok(Value::Text(v))
            }

            fn visit_bytes<E>(self, v: &[u8]) -> Result<Value, E> {
                Ok(Value::Bytes(v.to_vec()))
            }

            fn visit_byte_buf<E>(self, v: Vec<u8>) -> Result<Value, E> {
                Ok(Value::Bytes(v))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
                let mut items = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                while let Some(item) = seq.next_element()? {
                    items.push(item);
                }
                Ok(Value::Array(items))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
                let mut entries = Vec::with_capacity(map.size_hint().unwrap_or(0));
                while let Some((k, v)) = map.next_entry::<String, Value>()? {
                    entries.push((k, v));
                }
                Ok(Value::Map(entries))
            }
        }
        deserializer.deserialize_any(ValueVisitor)
    }
}

#[derive(Debug)]
struct SerdeErr(String);

impl fmt::Display for SerdeErr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SerdeErr {}

impl ser::Error for SerdeErr {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

impl de::Error for SerdeErr {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

struct ValueSerializer;

impl serde::Serializer for ValueSerializer {
    type Ok = Value;
    type Error = SerdeErr;
    type SerializeSeq = SeqSer;
    type SerializeTuple = SeqSer;
    type SerializeTupleStruct = SeqSer;
    type SerializeTupleVariant = TupleVariantSer;
    type SerializeMap = MapSer;
    type SerializeStruct = MapSer;
    type SerializeStructVariant = StructVariantSer;

    fn serialize_bool(self, v: bool) -> Result<Value, SerdeErr> {
        Ok(Value::Bool(v))
    }

    fn serialize_i8(self, v: i8) -> Result<Value, SerdeErr> {
        Ok(Value::Int(i64::from(v)))
    }

    fn serialize_i16(self, v: i16) -> Result<Value, SerdeErr> {
        Ok(Value::Int(i64::from(v)))
    }

    fn serialize_i32(self, v: i32) -> Result<Value, SerdeErr> {
        Ok(Value::Int(i64::from(v)))
    }

    fn serialize_i64(self, v: i64) -> Result<Value, SerdeErr> {
        Ok(Value::Int(v))
    }

    fn serialize_u8(self, v: u8) -> Result<Value, SerdeErr> {
        Ok(Value::Int(i64::from(v)))
    }

    fn serialize_u16(self, v: u16) -> Result<Value, SerdeErr> {
        Ok(Value::Int(i64::from(v)))
    }

    fn serialize_u32(self, v: u32) -> Result<Value, SerdeErr> {
        Ok(Value::Int(i64::from(v)))
    }

    fn serialize_u64(self, v: u64) -> Result<Value, SerdeErr> {
        i64::try_from(v)
            .map(Value::Int)
            .map_err(|_| SerdeErr("u64 exceeds i64::MAX".to_string()))
    }

    fn serialize_f32(self, v: f32) -> Result<Value, SerdeErr> {
        Ok(Value::Float(f64::from(v)))
    }

    fn serialize_f64(self, v: f64) -> Result<Value, SerdeErr> {
        Ok(Value::Float(v))
    }

    fn serialize_char(self, v: char) -> Result<Value, SerdeErr> {
        Ok(Value::Text(v.to_string()))
    }

    fn serialize_str(self, v: &str) -> Result<Value, SerdeErr> {
        Ok(Value::Text(v.to_string()))
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<Value, SerdeErr> {
        Ok(Value::Bytes(v.to_vec()))
    }

    fn serialize_none(self) -> Result<Value, SerdeErr> {
        Ok(Value::Null)
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<Value, SerdeErr> {
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<Value, SerdeErr> {
        Ok(Value::Null)
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<Value, SerdeErr> {
        Ok(Value::Null)
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
    ) -> Result<Value, SerdeErr> {
        Ok(Value::Text(variant.to_string()))
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<Value, SerdeErr> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        value: &T,
    ) -> Result<Value, SerdeErr> {
        Ok(Value::Map(vec![(
            variant.to_string(),
            value.serialize(self)?,
        )]))
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<SeqSer, SerdeErr> {
        Ok(SeqSer(Vec::with_capacity(len.unwrap_or(0))))
    }

    fn serialize_tuple(self, len: usize) -> Result<SeqSer, SerdeErr> {
        Ok(SeqSer(Vec::with_capacity(len)))
    }

    fn serialize_tuple_struct(self, _name: &'static str, len: usize) -> Result<SeqSer, SerdeErr> {
        Ok(SeqSer(Vec::with_capacity(len)))
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<TupleVariantSer, SerdeErr> {
        Ok(TupleVariantSer {
            variant: variant.to_string(),
            items: Vec::with_capacity(len),
        })
    }

    fn serialize_map(self, len: Option<usize>) -> Result<MapSer, SerdeErr> {
        Ok(MapSer {
            entries: Vec::with_capacity(len.unwrap_or(0)),
            next_key: None,
        })
    }

    fn serialize_struct(self, _name: &'static str, len: usize) -> Result<MapSer, SerdeErr> {
        Ok(MapSer {
            entries: Vec::with_capacity(len),
            next_key: None,
        })
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        variant: &'static str,
        len: usize,
    ) -> Result<StructVariantSer, SerdeErr> {
        Ok(StructVariantSer {
            variant: variant.to_string(),
            entries: Vec::with_capacity(len),
        })
    }
}

struct SeqSer(Vec<Value>);

impl SerializeSeq for SeqSer {
    type Ok = Value;
    type Error = SerdeErr;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), SerdeErr> {
        self.0.push(value.serialize(ValueSerializer)?);
        Ok(())
    }

    fn end(self) -> Result<Value, SerdeErr> {
        Ok(Value::Array(self.0))
    }
}

impl SerializeTuple for SeqSer {
    type Ok = Value;
    type Error = SerdeErr;

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), SerdeErr> {
        self.0.push(value.serialize(ValueSerializer)?);
        Ok(())
    }

    fn end(self) -> Result<Value, SerdeErr> {
        Ok(Value::Array(self.0))
    }
}

impl SerializeTupleStruct for SeqSer {
    type Ok = Value;
    type Error = SerdeErr;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), SerdeErr> {
        self.0.push(value.serialize(ValueSerializer)?);
        Ok(())
    }

    fn end(self) -> Result<Value, SerdeErr> {
        Ok(Value::Array(self.0))
    }
}

struct TupleVariantSer {
    variant: String,
    items: Vec<Value>,
}

impl SerializeTupleVariant for TupleVariantSer {
    type Ok = Value;
    type Error = SerdeErr;

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), SerdeErr> {
        self.items.push(value.serialize(ValueSerializer)?);
        Ok(())
    }

    fn end(self) -> Result<Value, SerdeErr> {
        Ok(Value::Map(vec![(self.variant, Value::Array(self.items))]))
    }
}

struct MapSer {
    entries: Vec<(String, Value)>,
    next_key: Option<String>,
}

impl SerializeMap for MapSer {
    type Ok = Value;
    type Error = SerdeErr;

    fn serialize_key<T: Serialize + ?Sized>(&mut self, key: &T) -> Result<(), SerdeErr> {
        match key.serialize(ValueSerializer)? {
            Value::Text(text) => {
                self.next_key = Some(text);
                Ok(())
            }
            _ => Err(SerdeErr("CBOR map keys must be strings".to_string())),
        }
    }

    fn serialize_value<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), SerdeErr> {
        let key = self
            .next_key
            .take()
            .ok_or_else(|| SerdeErr("serialize_value called before serialize_key".to_string()))?;
        self.entries.push((key, value.serialize(ValueSerializer)?));
        Ok(())
    }

    fn end(self) -> Result<Value, SerdeErr> {
        Ok(Value::Map(self.entries))
    }
}

impl SerializeStruct for MapSer {
    type Ok = Value;
    type Error = SerdeErr;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), SerdeErr> {
        self.entries
            .push((key.to_string(), value.serialize(ValueSerializer)?));
        Ok(())
    }

    fn end(self) -> Result<Value, SerdeErr> {
        Ok(Value::Map(self.entries))
    }
}

struct StructVariantSer {
    variant: String,
    entries: Vec<(String, Value)>,
}

impl SerializeStructVariant for StructVariantSer {
    type Ok = Value;
    type Error = SerdeErr;

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        key: &'static str,
        value: &T,
    ) -> Result<(), SerdeErr> {
        self.entries
            .push((key.to_string(), value.serialize(ValueSerializer)?));
        Ok(())
    }

    fn end(self) -> Result<Value, SerdeErr> {
        Ok(Value::Map(vec![(self.variant, Value::Map(self.entries))]))
    }
}

struct ValueDeserializer<'a>(&'a Value);

impl<'de> serde::Deserializer<'de> for ValueDeserializer<'de> {
    type Error = SerdeErr;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, SerdeErr> {
        match self.0 {
            Value::Null => visitor.visit_unit(),
            Value::Bool(v) => visitor.visit_bool(*v),
            Value::Int(v) => visitor.visit_i64(*v),
            Value::Float(v) => visitor.visit_f64(*v),
            Value::Bytes(b) => visitor.visit_bytes(b),
            Value::Text(s) => visitor.visit_str(s),
            Value::Array(items) => visitor.visit_seq(SliceSeqAccess { items, index: 0 }),
            Value::Map(entries) => visitor.visit_map(SliceMapAccess { entries, index: 0 }),
        }
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, SerdeErr> {
        match self.0 {
            Value::Null => visitor.visit_none(),
            _ => visitor.visit_some(self),
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, SerdeErr> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, SerdeErr> {
        match self.0 {
            Value::Text(s) => visitor.visit_enum(s.as_str().into_deserializer()),
            Value::Map(entries) if entries.len() == 1 => {
                let (variant, payload) = &entries[0];
                visitor.visit_enum(EnumAccessImpl { variant, payload })
            }
            _ => Err(SerdeErr(
                "expected string or single-entry map for enum".to_string(),
            )),
        }
    }

    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, SerdeErr> {
        match self.0 {
            Value::Bytes(b) => visitor.visit_bytes(b),
            Value::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    let byte = item
                        .as_i64()
                        .and_then(|n| u8::try_from(n).ok())
                        .ok_or_else(|| SerdeErr("expected byte value".to_string()))?;
                    out.push(byte);
                }
                visitor.visit_byte_buf(out)
            }
            _ => self.deserialize_any(visitor),
        }
    }

    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, SerdeErr> {
        self.deserialize_bytes(visitor)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, SerdeErr> {
        match self.0 {
            // serde's default Vec<u8> calls deserialize_seq rather than deserialize_bytes.
            Value::Bytes(bytes) => visitor.visit_seq(BytesSeqAccess { bytes, index: 0 }),
            Value::Array(items) => visitor.visit_seq(SliceSeqAccess { items, index: 0 }),
            _ => self.deserialize_any(visitor),
        }
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        unit unit_struct tuple tuple_struct map struct identifier ignored_any
    }
}

struct BytesSeqAccess<'de> {
    bytes: &'de [u8],
    index: usize,
}

impl<'de> SeqAccess<'de> for BytesSeqAccess<'de> {
    type Error = SerdeErr;

    fn next_element_seed<T: de::DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, SerdeErr> {
        let Some(&byte) = self.bytes.get(self.index) else {
            return Ok(None);
        };
        self.index += 1;
        seed.deserialize(byte.into_deserializer()).map(Some)
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.bytes.len() - self.index)
    }
}

struct SliceSeqAccess<'de> {
    items: &'de [Value],
    index: usize,
}

impl<'de> SeqAccess<'de> for SliceSeqAccess<'de> {
    type Error = SerdeErr;

    fn next_element_seed<T: de::DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, SerdeErr> {
        let Some(item) = self.items.get(self.index) else {
            return Ok(None);
        };
        self.index += 1;
        seed.deserialize(ValueDeserializer(item)).map(Some)
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.items.len() - self.index)
    }
}

struct SliceMapAccess<'de> {
    entries: &'de [(String, Value)],
    index: usize,
}

impl<'de> MapAccess<'de> for SliceMapAccess<'de> {
    type Error = SerdeErr;

    fn next_key_seed<K: de::DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, SerdeErr> {
        let Some((key, _)) = self.entries.get(self.index) else {
            return Ok(None);
        };
        seed.deserialize(key.as_str().into_deserializer()).map(Some)
    }

    fn next_value_seed<V: de::DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, SerdeErr> {
        let (_, value) = &self.entries[self.index];
        self.index += 1;
        seed.deserialize(ValueDeserializer(value))
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.entries.len() - self.index)
    }
}

struct EnumAccessImpl<'de> {
    variant: &'de str,
    payload: &'de Value,
}

impl<'de> de::EnumAccess<'de> for EnumAccessImpl<'de> {
    type Error = SerdeErr;
    type Variant = VariantAccessImpl<'de>;

    fn variant_seed<V: de::DeserializeSeed<'de>>(
        self,
        seed: V,
    ) -> Result<(V::Value, Self::Variant), SerdeErr> {
        let val = seed.deserialize(self.variant.into_deserializer())?;
        Ok((val, VariantAccessImpl(self.payload)))
    }
}

struct VariantAccessImpl<'de>(&'de Value);

impl<'de> de::VariantAccess<'de> for VariantAccessImpl<'de> {
    type Error = SerdeErr;

    fn unit_variant(self) -> Result<(), SerdeErr> {
        Ok(())
    }

    fn newtype_variant_seed<T: de::DeserializeSeed<'de>>(
        self,
        seed: T,
    ) -> Result<T::Value, SerdeErr> {
        seed.deserialize(ValueDeserializer(self.0))
    }

    fn tuple_variant<V: Visitor<'de>>(self, _len: usize, visitor: V) -> Result<V::Value, SerdeErr> {
        serde::Deserializer::deserialize_seq(ValueDeserializer(self.0), visitor)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, SerdeErr> {
        serde::Deserializer::deserialize_map(ValueDeserializer(self.0), visitor)
    }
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

fn encode_into(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::Null => out.push(0xf6),
        Value::Bool(flag) => out.push(if *flag { 0xf5 } else { 0xf4 }),
        Value::Int(number) if *number >= 0 => put_head(out, 0, *number as u64),
        Value::Int(number) => put_head(out, 1, (-1 - *number) as u64),
        Value::Float(number) => {
            out.push(0xfb);
            out.extend_from_slice(&number.to_be_bytes());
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
                encode_into(item, out);
            }
        }
        Value::Map(entries) => {
            put_head(out, 5, entries.len() as u64);
            for (key, item) in entries {
                put_head(out, 3, key.len() as u64);
                out.extend_from_slice(key.as_bytes());
                encode_into(item, out);
            }
        }
    }
}

struct Reader<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], DecodeError> {
        if self.data.len() - self.position < count {
            return Err(DecodeError::Truncated);
        }
        let slice = &self.data[self.position..self.position + count];
        self.position += count;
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
        let mut argument = 0u64;
        for byte in self.take(1 << (info - 24))? {
            argument = (argument << 8) | u64::from(*byte);
        }
        Ok((major, info, argument))
    }

    fn length(&mut self, info: u8, argument: u64) -> Result<usize, DecodeError> {
        if info > 27 {
            return Err(if info == 31 {
                DecodeError::Unsupported
            } else {
                DecodeError::Malformed
            });
        }
        usize::try_from(argument).map_err(|_| DecodeError::Truncated)
    }

    fn item(&mut self, depth: usize) -> Result<Value, DecodeError> {
        if depth > MAX_DEPTH {
            return Err(DecodeError::TooDeep);
        }
        let (major, info, argument) = self.head()?;
        if major < 2 && info > 27 {
            return Err(DecodeError::Malformed);
        }
        match major {
            0 => i64::try_from(argument)
                .map(Value::Int)
                .map_err(|_| DecodeError::IntRange),
            1 => i64::try_from(argument)
                .map(|number| Value::Int(-1 - number))
                .map_err(|_| DecodeError::IntRange),
            2 | 3 => {
                let length = self.length(info, argument)?;
                let bytes = self.take(length)?;
                if major == 2 {
                    Ok(Value::Bytes(bytes.to_vec()))
                } else {
                    String::from_utf8(bytes.to_vec())
                        .map(Value::Text)
                        .map_err(|_| DecodeError::BadUtf8)
                }
            }
            4 => {
                let count = self.length(info, argument)?;
                if count > self.data.len() - self.position {
                    return Err(DecodeError::Truncated);
                }
                let mut items = Vec::with_capacity(count);
                for _ in 0..count {
                    items.push(self.item(depth + 1)?);
                }
                Ok(Value::Array(items))
            }
            5 => {
                let count = self.length(info, argument)?;
                if count > (self.data.len() - self.position) / 2 {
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
                25 => Ok(Value::Float(half_to_f64(argument as u16))),
                26 => Ok(Value::Float(f64::from(f32::from_bits(argument as u32)))),
                27 => Ok(Value::Float(f64::from_bits(argument))),
                _ => Err(DecodeError::Unsupported),
            },
        }
    }
}

fn half_to_f64(bits: u16) -> f64 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((bits >> 10) & 31);
    let fraction = f64::from(bits & 1023);
    sign * match exponent {
        0 => fraction * 2f64.powi(-24),
        31 if fraction == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        _ => (1.0 + fraction / 1024.0) * 2f64.powi(exponent - 15),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Sample {
        id: i64,
        name: String,
        tags: Vec<String>,
        flag: Option<bool>,
    }

    #[test]
    fn round_trips_primitives_and_serde() {
        let sample = Sample {
            id: -42,
            name: "привет".to_string(),
            tags: vec!["a".to_string(), "b".to_string()],
            flag: Some(true),
        };
        let bytes = to_bytes(&sample).unwrap();
        let decoded: Sample = from_bytes(&bytes).unwrap();
        assert_eq!(decoded, sample);
    }

    #[test]
    fn deserializes_cbor_bytes_into_vec_u8() {
        #[derive(Debug, PartialEq, Deserialize)]
        struct Body {
            body: Vec<u8>,
        }
        let encoded = Value::Map(vec![(
            "body".to_string(),
            Value::Bytes(vec![0xde, 0xad, 0xbe, 0xef]),
        )])
        .encode();
        let decoded: Body = from_bytes(&encoded).unwrap();
        assert_eq!(decoded.body, vec![0xde, 0xad, 0xbe, 0xef]);
    }

    #[test]
    fn refuses_host_disallowed_cbor() {
        assert_eq!(Value::decode(&[0x9f, 0xff]), Err(DecodeError::Unsupported));
        assert_eq!(Value::decode(&[0xc1, 0x00]), Err(DecodeError::Unsupported));
        assert_eq!(
            Value::decode(&[0xa1, 0x01, 0x01]),
            Err(DecodeError::KeyNotText)
        );
        assert_eq!(
            Value::decode(&[0x62, 0xc3, 0x28]),
            Err(DecodeError::BadUtf8)
        );
        assert_eq!(Value::decode(&[0x00, 0x00]), Err(DecodeError::TrailingData));
        assert_eq!(Value::decode(&[0x81; 40]), Err(DecodeError::TooDeep));
    }
}
