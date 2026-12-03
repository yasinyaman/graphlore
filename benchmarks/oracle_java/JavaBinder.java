// What javac binds each name of a project to, one JSON line per use, in the
// shape `verify_cases.py --binding` reads (`file`, `line`, `expr`, `to_file`,
// `to_line`, `what`): the project is parsed and attributed with javac's own
// tree API (com.sun.source), and `Trees.getElement` answers for each
// identifier, member select, construction and method reference. A name bound
// to something no file of the project declares (the JDK's) is left out.
//
//     java benchmarks/oracle_java/JavaBinder.java PROJECT_DIR
import com.sun.source.tree.*;
import com.sun.source.util.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import java.util.stream.*;
import javax.lang.model.element.*;
import javax.tools.*;

public class JavaBinder {
    public static void main(String[] args) throws Exception {
        Path root = Paths.get(args[0]).toAbsolutePath().normalize();
        List<Path> files;
        try (Stream<Path> walk = Files.walk(root)) {
            files = walk.filter(p -> p.toString().endsWith(".java")).sorted().collect(Collectors.toList());
        }
        JavaCompiler jc = ToolProvider.getSystemJavaCompiler();
        StandardJavaFileManager fm = jc.getStandardFileManager(null, null, StandardCharsets.UTF_8);
        Path out = Files.createTempDirectory("binder");
        JavacTask task = (JavacTask) jc.getTask(null, fm, d -> {}, List.of("-proc:none", "-d", out.toString()),
                null, fm.getJavaFileObjectsFromPaths(files));
        List<CompilationUnitTree> units = new ArrayList<>();
        task.parse().forEach(units::add);
        task.analyze();
        Trees trees = Trees.instance(task);
        SourcePositions pos = trees.getSourcePositions();
        for (CompilationUnitTree unit : units) {
            new TreePathScanner<Void, Void>() {
                void emit(Tree at, String expr) {
                    Element e = trees.getElement(getCurrentPath());
                    if (e == null) return;
                    TreePath decl = trees.getPath(e);
                    if (decl == null) return;
                    CompilationUnitTree dunit = decl.getCompilationUnit();
                    Path dfile = Paths.get(dunit.getSourceFile().toUri());
                    if (!dfile.startsWith(root)) return;
                    long start = pos.getStartPosition(unit, at);
                    if (start < 0) return;
                    long line = unit.getLineMap().getLineNumber(start);
                    long toLine = nameLine(dunit, decl.getLeaf(), e);
                    if (toLine <= 0) return;
                    // (`super(…)` / `this(…)`: the constructor, by its class's name)
                    if (e.getKind() == ElementKind.CONSTRUCTOR && (expr.equals("super") || expr.equals("this")))
                        expr = e.getEnclosingElement().getSimpleName().toString();
                    String what = e.getKind().isClass() || e.getKind().isInterface() ? "type"
                            : e.getKind() == ElementKind.TYPE_PARAMETER ? "TypeParameter" : e.getKind().toString();
                    System.out.println("{\"file\": " + q(root.relativize(Paths.get(unit.getSourceFile().toUri())).toString())
                            + ", \"line\": " + line + ", \"expr\": " + q(expr)
                            + ", \"to_file\": " + q(root.relativize(dfile).toString())
                            + ", \"to_line\": " + toLine + ", \"what\": " + q(what) + "}");
                }

                // the line of a declaration's name, past its annotations
                long nameLine(CompilationUnitTree dunit, Tree leaf, Element e) {
                    long start = pos.getStartPosition(dunit, leaf);
                    if (start < 0) return -1;
                    ModifiersTree mods = leaf instanceof ClassTree ? ((ClassTree) leaf).getModifiers()
                            : leaf instanceof MethodTree ? ((MethodTree) leaf).getModifiers()
                            : leaf instanceof VariableTree ? ((VariableTree) leaf).getModifiers() : null;
                    if (mods != null) {
                        long end = pos.getEndPosition(dunit, mods);
                        if (end > start) start = end;
                    }
                    String name = e.getKind() == ElementKind.CONSTRUCTOR
                            ? e.getEnclosingElement().getSimpleName().toString() : e.getSimpleName().toString();
                    try {
                        String text = dunit.getSourceFile().getCharContent(true).toString();
                        int at = text.indexOf(name, (int) start);
                        if (at >= 0) start = at;
                    } catch (Exception ignored) {
                    }
                    return dunit.getLineMap().getLineNumber(start);
                }

                @Override
                public Void visitIdentifier(IdentifierTree t, Void v) {
                    emit(t, t.getName().toString());
                    return super.visitIdentifier(t, v);
                }

                @Override
                public Void visitMemberSelect(MemberSelectTree t, Void v) {
                    emit(t, t.getIdentifier().toString());
                    return super.visitMemberSelect(t, v);
                }

                @Override
                public Void visitNewClass(NewClassTree t, Void v) {
                    Tree id = t.getIdentifier();
                    String name = id.toString().replaceAll("<.*", "");
                    emit(t, name.substring(name.lastIndexOf('.') + 1));
                    return super.visitNewClass(t, v);
                }

                @Override
                public Void visitMemberReference(MemberReferenceTree t, Void v) {
                    emit(t, t.getName().toString());
                    return super.visitMemberReference(t, v);
                }
            }.scan(unit, null);
        }
    }

    static String q(String s) {
        return "\"" + s.replace("\\", "\\\\").replace("\"", "\\\"") + "\"";
    }
}
