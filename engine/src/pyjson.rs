//! `load_json`: a JSON file read straight into Python objects, a piece of the
//! file at a time.
//!
//! `json.loads(path.read_text())` holds the whole file as one Python string
//! first, and one character outside ASCII makes CPython keep every character
//! of it in four bytes: a 1.4 GB graph.json took 5.3 GB as text before the
//! first object was made, 8.2 GB at the peak. Here the file is read through a
//! buffer and each value becomes its Python object as it is parsed, so the
//! text is never whole in memory; a string met again (a node's id in every
//! edge that names it, a relation, a confidence, a path) is the one object it
//! was the first time.
//!
//! What it gives is what `json.loads` gives: dicts in the order their keys are
//! written (a key written twice keeps its first place and its last value),
//! lists, str, int, float, bool and None. What serde_json does not read
//! (`NaN`, a document nested deeper than 128 levels) is an error, and the
//! caller reads the file the old way; an integer beyond 64 bits reads as a
//! float where `json.loads` keeps it an int (no graph.json holds one).

use std::collections::HashMap;
use std::fmt;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyFloat, PyList, PyString};
use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};

/// Strings longer than this are not looked up again: a docstring or a long
/// path is met once, and keeping it in the table would only cost memory.
const SHARED_MAX: usize = 256;

struct Ctx<'py> {
    py: Python<'py>,
    strings: HashMap<Box<str>, Py<PyString>, foldhash::fast::RandomState>,
}

impl<'py> Ctx<'py> {
    fn string(&mut self, s: &str) -> Bound<'py, PyAny> {
        if s.len() > SHARED_MAX {
            return PyString::new(self.py, s).into_any();
        }
        if let Some(known) = self.strings.get(s) {
            return known.bind(self.py).clone().into_any();
        }
        let made = PyString::new(self.py, s);
        self.strings.insert(s.into(), made.clone().unbind());
        made.into_any()
    }
}

struct Value<'a, 'py>(&'a mut Ctx<'py>);

impl<'de, 'py> DeserializeSeed<'de> for Value<'_, 'py> {
    type Value = Bound<'py, PyAny>;

    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de, 'py> Visitor<'de> for Value<'_, 'py> {
    type Value = Bound<'py, PyAny>;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
        Ok(PyBool::new(self.0.py, v).to_owned().into_any())
    }

    fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
        Ok(v.into_pyobject(self.0.py).map_err(E::custom)?.into_any())
    }

    fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
        Ok(v.into_pyobject(self.0.py).map_err(E::custom)?.into_any())
    }

    fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
        Ok(PyFloat::new(self.0.py, v).into_any())
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        Ok(self.0.string(v))
    }

    fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
        Ok(self.0.py.None().into_bound(self.0.py))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut items = Vec::with_capacity(seq.size_hint().unwrap_or(0));
        while let Some(item) = seq.next_element_seed(Value(&mut *self.0))? {
            items.push(item);
        }
        Ok(PyList::new(self.0.py, items).map_err(de::Error::custom)?.into_any())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let dict = PyDict::new(self.0.py);
        while let Some(key) = map.next_key_seed(Value(&mut *self.0))? {
            let value = map.next_value_seed(Value(&mut *self.0))?;
            dict.set_item(key, value).map_err(de::Error::custom)?;
        }
        Ok(dict.into_any())
    }
}

/// The JSON document at `path` as Python objects, or the reason it could not
/// be read that way.
pub fn load<'py>(py: Python<'py>, path: &Path) -> Result<Bound<'py, PyAny>, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut de = serde_json::Deserializer::from_reader(BufReader::with_capacity(1 << 20, file));
    let mut ctx = Ctx { py, strings: HashMap::default() };
    let value = Value(&mut ctx).deserialize(&mut de).map_err(|e| e.to_string())?;
    de.end().map_err(|e| e.to_string())?;
    Ok(value)
}
