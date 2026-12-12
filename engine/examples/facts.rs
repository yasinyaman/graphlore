//! `cargo run --example facts -- <file> [as-name]`: print a file's imports and references.
fn main() {
    let path = std::env::args().nth(1).expect("file");
    let rel = std::env::args().nth(2).unwrap_or_else(|| path.clone());
    let src = std::fs::read(&path).unwrap();
    let f = graphlore_engine::file_facts(&src, &rel);
    println!("package: {:?}", f.package);
    for i in &f.imports {
        println!(
            "I L{} {:?} {:?} {:?} alias={:?} {:?}{}{}",
            i.line,
            i.form,
            i.module,
            i.names,
            i.alias,
            i.runs,
            if i.is_static { " static" } else { "" },
            if i.system { " system" } else { "" }
        );
    }
    for l in &f.locals {
        let from = l.from_def.map(|d| f.defs[d].qualname.clone()).unwrap_or_default();
        println!(
            "L {} : {} declared={} field={} in={} byte={} until={} after={}",
            l.name,
            l.path.join("."),
            l.declared,
            l.field,
            from,
            l.byte,
            l.until,
            l.after
        );
    }
    for d in &f.defs {
        if std::env::var_os("FACTS_DEFS").is_some() {
            let parent = d.parent.map(|p| f.defs[p].qualname.clone()).unwrap_or_default();
            println!(
                "DEF {} {:?} parent={} static={} private={} bytes={}..{}",
                d.qualname, d.kind, parent, d.is_static, d.private, d.start_byte, d.end_byte
            );
        }
        if std::env::var_os("FACTS_PLIST").is_some() && !d.plist.is_empty() {
            let ps: Vec<String> = d
                .plist
                .iter()
                .map(|p| format!("{}:{}<{}>", p.name, p.ty.join("."), p.written))
                .collect();
            println!("P {} {}", d.qualname, ps.join(", "));
        }
        if d.value_path.is_some() || d.declared_type.is_some() {
            println!(
                "D {} {:?} value={:?} declared={:?}",
                d.qualname, d.kind, d.value_path, d.declared_type
            );
        }
    }
    for r in &f.refs {
        let from = r.from_def.map(|d| f.defs[d].qualname.clone()).unwrap_or_default();
        println!(
            "R L{} {:?} {} [{}] from={} owner={:?}",
            r.line,
            r.kind,
            r.path.join("."),
            r.context,
            from,
            r.rare().from_owner
        );
        if std::env::var("FACTS_ARGS").is_ok() && r.args.is_some() {
            println!("  args={:?} targs={:?} hints={:?}", r.args, r.targs, r.hints);
        }
    }
}
