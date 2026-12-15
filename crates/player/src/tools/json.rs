//! Lightweight JSON navigation helper (`JsonBrowser`).

use serde_json::Value;

/// Ergonomic wrapper around `serde_json::Value` for navigating nested payloads.
#[derive(Debug, Clone)]
pub struct JsonBrowser {
    value: Value,
}

impl JsonBrowser {
    /// Wrap a [`serde_json::Value`].
    pub fn from_value(value: Value) -> Self {
        Self { value }
    }

    /// Parse a JSON string into a [`JsonBrowser`].
    pub fn parse(input: &str) -> Result<Self, serde_json::Error> {
        let value: Value = serde_json::from_str(input)?;
        Ok(Self { value })
    }

    /// Parse JSON bytes into a [`JsonBrowser`].
    pub fn parse_bytes(input: &[u8]) -> Result<Self, serde_json::Error> {
        let value: Value = serde_json::from_slice(input)?;
        Ok(Self { value })
    }

    /// Return a null [`JsonBrowser`].
    pub fn null() -> Self {
        Self { value: Value::Null }
    }

    /// Access an object field by key, returning `Null` if missing.
    pub fn get(&self, key: &str) -> Self {
        match self.value.get(key) {
            Some(v) => Self { value: v.clone() },
            None => Self::null(),
        }
    }

    /// Access an array element by index, returning `Null` if out of bounds.
    pub fn index(&self, idx: usize) -> Self {
        match self.value.get(idx) {
            Some(v) => Self { value: v.clone() },
            None => Self::null(),
        }
    }

    /// Return the elements of a JSON array, or an empty `Vec` if not an array.
    pub fn values(&self) -> Vec<Self> {
        match &self.value {
            Value::Array(arr) => arr.iter().cloned().map(Self::from_value).collect(),
            _ => Vec::new(),
        }
    }

    /// Return the string value if this node is a JSON string, or number/bool formatted as string.
    pub fn text(&self) -> Option<String> {
        match &self.value {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            Value::Bool(b) => Some(b.to_string()),
            _ => None,
        }
    }

    /// Return the value as `f64` if numeric.
    pub fn as_f64(&self) -> Option<f64> {
        self.value.as_f64()
    }

    /// Return the value as `i64` if integer.
    pub fn as_i64(&self) -> Option<i64> {
        self.value.as_i64()
    }

    /// Return the value as `u64` if unsigned integer.
    pub fn as_u64(&self) -> Option<u64> {
        self.value.as_u64()
    }

    /// Return the value as `bool` if boolean.
    pub fn as_bool(&self) -> Option<bool> {
        self.value.as_bool()
    }

    /// Returns `true` if this node is `Value::Null`.
    pub fn is_null(&self) -> bool {
        self.value.is_null()
    }

    /// Access the underlying [`serde_json::Value`].
    pub fn as_value(&self) -> &Value {
        &self.value
    }
}
