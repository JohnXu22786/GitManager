use crate::product_alloc::{self, AllocationContext, AllocationSite};
use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::fmt;

use crate::product_store::{ProjectSnapshot, StoreError};

pub(crate) fn parse_snapshot_with_allocations(
    bytes: &[u8],
    allocations: &mut AllocationContext,
) -> Result<ProjectSnapshot, StoreError> {
    serde_json::from_value(parse_tree(bytes, allocations)?).map_err(StoreError::from)
}

// A single tree, not a preflight followed by a second parse. Array backing
// storage, object keys and copied string values are real failpoints. The map
// nodes, serde reader scratch, diagnostics and typed DTO construction retain
// their legacy allocation behaviour; this is not whole-request OOM recovery.
fn parse_tree(bytes: &[u8], cx: &mut AllocationContext) -> Result<Value, StoreError> {
    let mut de = serde_json::Deserializer::from_slice(bytes);
    let mut state = State { cx, failure: None };
    let result = Node(&mut state).deserialize(&mut de);
    match result {
        Err(_) if state.failure.is_some() => Err(state.failure.unwrap().into()),
        Err(error) => Err(error.into()),
        Ok(value) => {
            de.end()?;
            Ok(value)
        }
    }
}

struct State<'a> {
    cx: &'a mut AllocationContext,
    // Per call, not cx.first_failure() which may belong to a prior call.
    failure: Option<product_alloc::AllocationFailure>,
}
impl State<'_> {
    fn convert<T, E: de::Error>(
        &mut self, result: Result<T, product_alloc::AllocationFailure>,
    ) -> Result<T, E> {
        result.map_err(|failure| {
            self.failure = Some(failure);
            E::custom("snapshot allocation refused")
        })
    }

    fn string<E: de::Error>(&mut self, s: &str) -> Result<String, E> {
        let result = product_alloc::try_copy_str(s, self.cx, AllocationSite::String);
        self.convert(result)
    }

    fn push<E: de::Error>(&mut self, values: &mut Vec<Value>, value: Value) -> Result<(), E> {
        if values.len() == values.capacity() {
            // Geometric growth like Vec::push, rather than repeated exact
            // one-element reservations for a large snapshot array.
            let additional = values.len().max(4);
            let result = product_alloc::try_reserve(values, additional, self.cx, AllocationSite::Vector);
            self.convert(result)?;
        }
        values.push(value);
        Ok(())
    }
}

struct Key<'a, 'b>(&'a mut State<'b>);
impl<'de> DeserializeSeed<'de> for Key<'_, '_> {
    type Value = String;
    fn deserialize<D: Deserializer<'de>>(self, de: D) -> Result<String, D::Error> {
        de.deserialize_string(self)
    }
}
impl<'de> Visitor<'de> for Key<'_, '_> {
    type Value = String;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result { f.write_str("a string") }
    fn visit_str<E: de::Error>(self, key: &str) -> Result<String, E> { self.0.string(key) }
    fn visit_string<E: de::Error>(self, key: String) -> Result<String, E> { Ok(key) }
}

struct Node<'a, 'b>(&'a mut State<'b>);
impl<'de> DeserializeSeed<'de> for Node<'_, '_> {
    type Value = Value;
    fn deserialize<D: Deserializer<'de>>(self, de: D) -> Result<Value, D::Error> {
        de.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for Node<'_, '_> {
    type Value = Value;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("JSON without duplicate keys")
    }
    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Value, E> { Ok(v.into()) }
    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Value, E> { Ok(v.into()) }
    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Value, E> { Ok(v.into()) }
    fn visit_f64<E: de::Error>(self, _: f64) -> Result<Value, E> {
        Err(E::custom("floating point values are not part of the store format"))
    }
    fn visit_str<E: de::Error>(self, v: &str) -> Result<Value, E> {
        self.0.string(v).map(Value::String)
    }
    fn visit_string<E: de::Error>(self, v: String) -> Result<Value, E> { Ok(v.into()) }
    fn visit_unit<E: de::Error>(self) -> Result<Value, E> { Ok(Value::Null) }
    fn visit_none<E: de::Error>(self) -> Result<Value, E> { Ok(Value::Null) }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = seq.next_element_seed(Node(&mut *self.0))? {
            self.0.push(&mut values, value)?;
        }
        Ok(Value::Array(values))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
        let mut values = Map::new();
        while let Some(key) = map.next_key_seed(Key(&mut *self.0))? {
            // Strict historically parses the duplicate's value first.
            let value = map.next_value_seed(Node(&mut *self.0))?;
            if values.insert(key, value).is_some() {
                return Err(de::Error::custom("duplicate JSON member"));
            }
        }
        Ok(Value::Object(values))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::product_alloc::{AllocationFailureKind, AllocationSite};
    use crate::product_store::PointerCodecFailure;
    use std::num::NonZeroUsize;

    #[test]
    fn nested_tree_owns_each_refusable_allocation_and_retries() {
        let bytes = br#"{"k\u0065y":[[["s\u0074ring"]]]}"#;
        let expected = serde_json::json!({"key": [[["string"]]]});
        let mut base = AllocationContext::new();
        assert_eq!(parse_tree(bytes, &mut base).unwrap(), expected);
        let sites = [AllocationSite::String, AllocationSite::String,
            AllocationSite::Vector, AllocationSite::Vector, AllocationSite::Vector];
        assert_eq!(base.growth_requests(), sites.len());
        for (i, site) in sites.into_iter().enumerate() {
            let mut cx = AllocationContext::fail_nth_growth(NonZeroUsize::new(i + 1).unwrap(), false);
            let Err(StoreError::PointerCodec(PointerCodecFailure::Allocation(failure))) =
                parse_tree(bytes, &mut cx) else { panic!("expected nested allocation refusal") };
            assert_eq!(failure.kind, AllocationFailureKind::Injected);
            assert_eq!(failure.site, site);
            assert_eq!(cx.growth_requests(), i + 1);
            assert_eq!(parse_tree(bytes, &mut cx).unwrap(), expected);
            assert!(matches!(parse_tree(b"{!", &mut cx), Err(StoreError::Corrupt(_))));
        }
    }

    #[test]
    fn syntax_and_duplicate_errors_match_strict_with_coordinates() {
        for bytes in [br#"{"x":0,"x":0.5}"#.as_slice(), br#"{"x":0,"x":]}"#,
            br#"{"x":0,"\u0078":null}"#, b"[[1,]]", b"null false", b"-0", b"{", b""] {
            let legacy = super::super::parse::<Value>(bytes).unwrap_err().to_string();
            let Err(StoreError::Corrupt(actual)) = parse_tree(bytes, &mut AllocationContext::new()) else {
                panic!("expected syntax error")
            };
            assert_eq!(actual, legacy);
        }
    }
}
