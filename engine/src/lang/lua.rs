//! Lua: the generic rule reads its definitions as `spans.py` does. A
//! `function_declaration` is named by its `name` field as written (`helper`,
//! `M.add`, `M:method`), a `local name = function … end` by the name it is
//! bound to; a function assigned to a field (`M.mul = function … end`) is no
//! definition, as in `spans.py`.

use super::LanguageModule;

pub struct Lua;

impl LanguageModule for Lua {}
