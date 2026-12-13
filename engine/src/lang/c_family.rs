//! C and C++. Function names live in a declarator chain (handled by the generic
//! walk, prototypes included); `Session::Get` defined outside its class belongs
//! to `Session`. A `.h` file is C unless it reads as C++. `#include "x"` names
//! a file, `#include <x>` a system header (or a project one on the include
//! path); `class A : public B` makes `A` extend `B`.

use crate::parse::Fields;
use crate::parse::Kinds;
use std::sync::LazyLock;

use regex::bytes::Regex;
use tree_sitter::Node;

use super::{Lang, LanguageModule};
use crate::facts::{DefKind, ImportFact, ImportForm, RefKind};
use crate::generic::{self, kids, text};
use crate::refs::{import, is_extern, path_of, string_value};

pub struct CFamily;

/// `spans._OBJC_HEADER_MARK`.
static OBJC_HEADER_MARK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^[ \t]*@(?:interface|protocol|implementation|class|end|import|property)\b")
        .expect("valid regex")
});

/// `spans._CPP_HEADER_MARK`.
static CPP_HEADER_MARK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?m)^[ \t]*(?:class\s+\w|namespace\b|template\s*<|using\s+namespace\b|(?:public|private|protected)\s*:)",
    )
    .expect("valid regex")
});

impl LanguageModule for CFamily {
    /// A function or variable declared `static` at file scope: internal
    /// linkage, a name of its translation unit only (C 6.2.2p3; C++
    /// [basic.link]). A class's `static` member is no such thing.
    fn private_def(&self, node: Node, src: &[u8]) -> bool {
        let mut n = Some(node);
        for _ in 0..8 {
            let Some(x) = n else { return false };
            if matches!(x.kind_str(), "declaration" | "function_definition") {
                let is_static = kids(x).into_iter().any(|c| {
                    c.kind_str() == "storage_class_specifier" && generic::text(c, src) == "static"
                });
                let mut up = x.parent();
                while let Some(p) = up {
                    if p.kind_str().starts_with("preproc_")
                        || p.kind_str() == "linkage_specification"
                    {
                        up = p.parent();
                    } else {
                        break;
                    }
                }
                return is_static && up.is_some_and(|p| p.kind_str() == "translation_unit");
            }
            if matches!(x.kind_str(), "compound_statement" | "field_declaration_list") {
                return false;
            }
            n = x.parent();
        }
        false
    }

    /// Variables at file or namespace scope, and `static` data members of a
    /// class. An `extern` one names a variable defined elsewhere: it is kept
    /// as a declaration of it (`Def::decl_only`, no node), so a header that
    /// uses it has the name in scope and its type.
    fn state_defs<'t>(&self, n: Node<'t>, src: &[u8]) -> Vec<(Node<'t>, Node<'t>, DefKind)> {
        // (only a declaration or a field's can be one: asked of every node,
        // the walk up from each below cost its depth, `parent()` included)
        if !matches!(n.kind_str(), "declaration" | "field_declaration") {
            return Vec::new();
        }
        let words = |n: Node| -> Vec<String> {
            kids(n)
                .into_iter()
                .filter(|c| matches!(c.kind_str(), "storage_class_specifier" | "type_qualifier"))
                .map(|c| generic::text(c, src))
                .collect()
        };
        let in_class = n.kind_str() == "field_declaration"
            && n.parent().is_some_and(|p| p.kind_str() == "field_declaration_list");
        // (through the `#if` / `#ifdef` groups a file-level declaration sits
        // in, `#ifndef _WIN32 extern … #endif`, and the `extern "C" { … }` a
        // header wraps itself in)
        let mut up = n.parent();
        for _ in 0..12 {
            match up {
                Some(p)
                    if p.kind_str().starts_with("preproc_")
                        || p.kind_str() == "linkage_specification"
                        || (p.kind_str() == "declaration_list"
                            && p.parent()
                                .is_some_and(|q| q.kind_str() == "linkage_specification")) =>
                {
                    up = p.parent()
                }
                _ => break,
            }
        }
        let at_file = n.kind_str() == "declaration"
            && up.is_some_and(|p| {
                p.kind_str() == "translation_unit"
                    || (p.kind_str() == "declaration_list"
                        && p.parent().is_some_and(|q| q.kind_str() == "namespace_definition"))
            });
        let w = words(n);
        // C 6.2.2p4: a block-scope `extern` object is a declaration of the
        // external object, not a local. Ordinary and `static` locals stay out.
        let block_extern = n.kind_str() == "declaration"
            && up.is_some_and(|p| p.kind_str() == "compound_statement")
            && is_extern(n, src);
        if !(in_class || at_file || block_extern) {
            return Vec::new();
        }
        // (`ffc_internal ffc_inline` above a function: macro words the
        // grammar recovers into a declaration with no `;` of its own)
        let ended = n
            .child(n.child_count().saturating_sub(1))
            .is_some_and(|c| c.kind_str() == ";" && !c.is_missing());
        if !ended {
            return Vec::new();
        }
        let constant = w.iter().any(|x| x == "const" || x == "constexpr");
        let kind = match (in_class, constant) {
            (_, true) => DefKind::Constant,
            (true, false) => DefKind::Property,
            (false, false) => DefKind::Variable,
        };
        let mut out = Vec::new();
        let mut cursor = n.walk();
        for d in n.children_by_field_name("declarator", &mut cursor) {
            // `int x`, `int x = 1`, `int *p`, `int a[3]`; never a function
            let mut cur = d;
            for _ in 0..8 {
                match cur.kind_str() {
                    "identifier" | "field_identifier" => {
                        out.push((n, cur, kind));
                        break;
                    }
                    "init_declarator"
                    | "pointer_declarator"
                    | "array_declarator"
                    | "reference_declarator"
                    | "function_declarator"
                    | "parenthesized_declarator" => {
                        match cur.by_field("declarator").or_else(|| cur.named_child(0)) {
                            Some(next) => cur = next,
                            None => break,
                        }
                    }
                    _ => break,
                }
            }
        }
        out
    }

    fn refine(&self, lang: Lang, rel: &str, src: &[u8]) -> Option<Lang> {
        // (an Objective-C header: `spans._OBJC_HEADER_MARK`, asked first)
        if lang == Lang::C
            && rel.to_ascii_lowercase().ends_with(".h")
            && OBJC_HEADER_MARK.is_match(src)
        {
            return Some(Lang::ObjC);
        }
        if lang == Lang::C
            && rel.to_ascii_lowercase().ends_with(".h")
            && CPP_HEADER_MARK.is_match(src)
        {
            Some(Lang::Cpp)
        } else {
            None
        }
    }

    fn kind_of(&self, node: Node, _src: &[u8]) -> DefKind {
        match node.kind_str() {
            "class_specifier" => DefKind::Class,
            "union_specifier" => DefKind::Struct,
            // C and C++: an enumerator is a value of its enumeration, not
            // another enum. C binds it in the scope around the enumeration;
            // C++ does so only for an unscoped enumeration.
            "enumerator" => DefKind::EnumMember,
            k => generic::kind_of(k),
        }
    }

    fn scoped_enum_def(&self, node: Node, _src: &[u8]) -> bool {
        node.kind_str() == "enum_specifier"
            && generic::all_kids(node)
                .into_iter()
                .any(|c| matches!(c.kind_str(), "class" | "struct"))
    }

    fn imports_of(&self, n: Node, src: &[u8]) -> Option<Vec<ImportFact>> {
        if n.kind_str() == "preproc_include" {
            let p = n.by_field("path")?;
            let mut f = import(n, ImportForm::Module, string_value(p, src));
            f.system = p.kind_str() == "system_lib_string";
            return Some(vec![f]);
        }
        if crate::parse::current() != Some(Lang::Cpp) || n.kind_str() != "using_declaration" {
            return None;
        }
        let target = kids(n).into_iter().find(|c| {
            matches!(c.kind_str(), "identifier" | "namespace_identifier" | "qualified_identifier")
        })?;
        let parent = n.parent()?;
        let directive = generic::all_kids(n).iter().any(|c| c.kind_str() == "namespace");
        let namespace = match parent.kind_str() {
            "translation_unit" => None,
            "declaration_list" => {
                Some(parent.parent().filter(|p| p.kind_str() == "namespace_definition")?)
            }
            "compound_statement" if !directive => None,
            "field_declaration_list" if !directive => None,
            _ => return None,
        };
        if directive {
            let mut f = import(n, ImportForm::Wildcard, text(target, src).replace("::", "."));
            // A using-directive belongs to the namespace body that writes it.
            // Do not mistake one in a function body for one of the namespace.
            if let Some(ns) = namespace {
                f.scope = Some((ns.start_byte(), ns.end_byte()));
            }
            return Some(vec![f]);
        }
        // A using-declaration introduces just the nominated member. Its scope
        // and locus decide which overloads a bare name can mean. Class-scope
        // declarations are facts too, but class-member lookup handles them.
        if target.kind_str() != "qualified_identifier" {
            return None;
        }
        let path = text(target, src);
        let (module, name) = path.strip_prefix("::").unwrap_or(&path).rsplit_once("::")?;
        let mut f = import(n, ImportForm::From, module.replace("::", "."));
        f.names.push((name.to_string(), None));
        f.scope = match parent.kind_str() {
            "translation_unit" => None,
            "compound_statement" | "field_declaration_list" => {
                Some((parent.start_byte(), parent.end_byte()))
            }
            _ => namespace.map(|ns| (ns.start_byte(), ns.end_byte())),
        };
        Some(vec![f])
    }

    fn heritage_of(&self, n: Node, src: &[u8]) -> Vec<(RefKind, Vec<String>)> {
        kids(n)
            .into_iter()
            .filter(|c| c.kind_str() == "base_class_clause")
            .flat_map(kids)
            .filter(|c| c.kind_str() != "access_specifier")
            .filter_map(|c| path_of(c, src))
            .map(|p| (RefKind::Inherits, p))
            .collect()
    }

    fn builtins(&self) -> &'static [&'static str] {
        &[
            "printf", "fprintf", "sprintf", "snprintf", "malloc", "calloc", "realloc", "free",
            "memcpy", "memmove", "memset", "memcmp", "strlen", "strcmp", "strncmp", "strcpy",
            "strncpy", "strcat", "assert", "sizeof", "exit", "abort", "abs", "puts", "fopen",
            "fclose", "fread", "fwrite",
        ]
    }
}
