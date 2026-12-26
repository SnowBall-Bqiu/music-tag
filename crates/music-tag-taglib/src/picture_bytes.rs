//! Keep legacy numeric byte arrays on existing CLI and ABI calls. Current
//! desktop calls negotiate Base64 to avoid millions of intermediate nodes.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{
    de::{self, Visitor},
    Deserializer, Serialize, Serializer,
};
use std::{cell::Cell, fmt};

thread_local! {static COMPACT: Cell<bool> = const {Cell::new(false)};}
pub fn with_compact_pictures<T>(enabled: bool, body: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            COMPACT.set(self.0);
        }
    }
    let _restore = Restore(COMPACT.replace(enabled));
    body()
}
pub fn serialize<S: Serializer>(value: &[u8], out: S) -> Result<S::Ok, S::Error> {
    if COMPACT.get() {
        out.serialize_str(&STANDARD.encode(value))
    } else {
        value.serialize(out)
    }
}
pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
    const MAX: usize = 100 * 1024 * 1024;
    struct Bytes;
    impl<'de> Visitor<'de> for Bytes {
        type Value = Vec<u8>;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("a byte array or Base64 picture")
        }
        fn visit_str<E: de::Error>(self, s: &str) -> Result<Self::Value, E> {
            if s.len() > MAX.div_ceil(3) * 4 {
                return Err(E::custom("picture exceeds 100 MiB"));
            }
            let bytes = STANDARD.decode(s).map_err(E::custom)?;
            if bytes.len() > MAX {
                return Err(E::custom("picture exceeds 100 MiB"));
            }
            Ok(bytes)
        }
        fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut bytes = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(MAX));
            while let Some(b) = seq.next_element()? {
                if bytes.len() >= MAX {
                    return Err(de::Error::custom("picture exceeds 100 MiB"));
                }
                bytes.push(b);
            }
            Ok(bytes)
        }
    }
    d.deserialize_any(Bytes)
}
