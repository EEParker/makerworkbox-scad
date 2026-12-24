use scad_format::{apply, format};

fn formatted(source: &str) -> String {
    let edits = format(source).unwrap_or_else(|problem| panic!("{source}\n{problem}"));
    apply(source, &edits)
}

/// Checks the result, and that formatting it again changes nothing.
#[track_caller]
fn check(source: &str, expected: &str) {
    let result = formatted(source);
    assert_eq!(result, expected, "\n--- expected\n{expected}\n--- found\n{result}");
    assert_eq!(formatted(&result), result, "formatting twice");
}

#[test]
fn spaces() {
    check("a=1+2*-b;\n", "a = 1 + 2 * -b;\n");
    check(
        "x = [ for(i=[0:2:n-1]) if(i%2==0&&!z) each -i ] ;",
        "x = [for (i = [0:2:n - 1]) if (i % 2 == 0 && !z) each -i];\n",
    );
    check("y=a?b [ 0 ]:c . x( 1,2 );", "y = a ? b[0] : c.x(1, 2);\n");
    check("z = let ( a=1 ) -a;w=assert (a) [1];", "z = let(a = 1) -a;\nw = assert(a) [1];\n");
    check("f=function (x) x- 1;g = (f)(2)-f (3);", "f = function(x) x - 1;\ng = (f)(2) - f(3);\n");
    check("v=[for(i=0;i<3;i=i+1)i];", "v = [for (i = 0; i < 3; i = i + 1) i];\n");
    check(
        "#cube( 1 );% sphere(2);translate([1,0]) * !cube();",
        "#cube(1);\n%sphere(2);\ntranslate([1, 0]) *!cube();\n",
    );
    check("use<a.scad>include  <b.scad>\n", "use <a.scad>\ninclude <b.scad>\n");
}

#[test]
fn numbers_and_dots_stay_apart() {
    check("a = 1 .x + b. 2D;", "a = 1 .x + b. 2D;\n");
}

#[test]
fn statements_and_blocks() {
    check(
        "module part ( a,b=2 )\n{ cube(a); if(a>b) { sphere(b); }\nelse cube(); };\n\n\n\npart(1); part(2);\n\n",
        "module part(a, b = 2) {\n    cube(a);\n    if (a > b) {\n        sphere(b);\n    } else cube();\n};\n\n\
         part(1);\npart(2);\n",
    );
    check("union() {\n\n  cube();\n\n\n  sphere();\n\n}\n{}\n", "union() {\n    cube();\n\n    sphere();\n}\n{}\n");
    check(
        "if (a)\ntranslate(x)\nrotate(y)\ncube();\nelse if (b)\nsphere();\nelse\nfor (i = [0:3])\ncube(i);\n",
        "if (a)\n    translate(x)\n        rotate(y)\n        cube();\nelse if (b)\n    sphere();\nelse\n    \
         for (i = [0:3])\n        cube(i);\n",
    );
    check("if (a) x(); else y();\n", "if (a) x(); else y();\n");
    check(
        "translate(a)\n  difference() {\n  cube();\n  }\n",
        "translate(a)\n    difference() {\n        cube();\n    }\n",
    );
}

#[test]
fn else_belongs_to_the_closest_open_if() {
    check(
        "if (a)\nif (b) x();\nelse y();\nelse z();\nw();\n",
        "if (a)\n    if (b) x();\n    else y();\nelse z();\nw();\n",
    );
    check(
        "for (i = a) if (i) { x(); } // one\nelse { y(); }\n",
        "for (i = a) if (i) {\n    x();\n} // one\nelse {\n    y();\n}\n",
    );
}

#[test]
fn line_breaks_in_expressions_stay() {
    check(
        "function f(x) =\n  let(\n  a = x,\n  b = a > 1 ? 2\n  : 3\n  )\n  a ? b :\n  c;\n",
        "function f(x) =\n    let(\n        a = x,\n        b = a > 1 ? 2\n            : 3\n    )\n    a ? b :\n    c;\n",
    );
    check("module m(a,\n   b) {\n  cube();\n}\n", "module m(a,\n    b) {\n    cube();\n}\n");
    check("foo([\n1,2,\n3\n], bar(\na\n));\n", "foo([\n    1, 2,\n    3\n], bar(\n    a\n));\n");
    check("x = a +\nb +\nc;\n", "x = a +\n    b +\n    c;\n");
}

#[test]
fn choices_show_their_nesting() {
    check(
        "x = a\n? assert(b)\nc\n: assert(d)\ne\n? f\n: g;\n",
        "x = a\n    ? assert(b)\n        c\n    : assert(d)\n        e\n        ? f\n        : g;\n",
    );
    check(
        "x =\na ?\nb ? c :\nd :\ne ? f +\ng :\nh;\ny = 1;\n",
        "x =\n    a ?\n        b ? c :\n        d :\n    e ? f +\n        g :\n    h;\ny = 1;\n",
    );
    check(
        "f(\na\n? b\n: c\n? d\n: e,\ng\n);\n",
        "f(\n    a\n        ? b\n        : c\n        ? d\n        : e,\n    g\n);\n",
    );
}

#[test]
fn tables_stay_as_they_are_laid_out() {
    check("m=[[1,0],\n[0,1]];\n", "m = [[1, 0],\n     [0, 1]];\n");
    check("m = [\n  [ 1,-1, 10],\n  [-1, 1,  2]\n];\n", "m = [\n    [ 1, -1, 10],\n    [-1,  1,  2]\n];\n");
    check(
        "m = [\n  [\"a\",   1, x],\n  [\"long\",20, y], // two\n];\n",
        "m = [\n    [\"a\", 1, x],\n    [\"long\", 20, y], // two\n];\n",
    );
    check(
        "m = [\n  [\"a\",    1,  x],\n  [\"long\", 20, y],\n];\n",
        "m = [\n    [\"a\",    1,  x],\n    [\"long\", 20, y],\n];\n",
    );
    check("m = [\n  [10,5,1],\n  [1,20,5],\n];\n", "m = [\n    [10, 5, 1],\n    [1, 20, 5],\n];\n");
    check("m = [1,2, 3,4,\n   5,6, 7,8];\n", "m = [1, 2, 3, 4,\n     5, 6, 7, 8];\n");
}

#[test]
fn statements_stay_with_the_comment_for_all_of_them() {
    check(
        "width=10;height=20; // [1:100]\ncube(1);sphere(1);",
        "width = 10; height = 20; // [1:100]\ncube(1);\nsphere(1);\n",
    );
}

#[test]
fn large_tables_are_quick() {
    let table = format!("points = [\n{}];", "    [ 1, 2],\n    [10, 3],\n".repeat(25_000));
    let start = std::time::Instant::now();
    assert_eq!(formatted(&table), format!("{table}\n"));
    assert!(start.elapsed().as_secs() < 20);
}

#[test]
fn comments_stay_in_place() {
    check(
        "// Width\nw=5;// [1:10]\n/* [Look] */\n  s = \"a\";   // [a, b]\n\n\n// end   \n",
        "// Width\nw = 5; // [1:10]\n/* [Look] */\ns = \"a\"; // [a, b]\n\n// end\n",
    );
    check("a = 1;      // one\nbbb = 2;    // two\n", "a = 1;   // one\nbbb = 2; // two\n");
    check(
        "module m() // why\n{ // here\n// first\ncube(/* size */ 5 /* mm */);\n// last\n}\n",
        "module m() // why\n{ // here\n    // first\n    cube(/* size */ 5 /* mm */);\n    // last\n}\n",
    );
    check("f(a, // one\nb // two\n// three\n);\n", "f(a, // one\n    b // two\n    // three\n);\n");
    check("x = 1; /* a\n  b */ y = 2;\n", "x = 1; /* a\n  b */\ny = 2;\n");
    check("a = b * /* c */ -d;\n", "a = b * /* c */ -d;\n");
    check("*/* c */cube();\n", "* /* c */ cube();\n");
}

#[test]
fn line_ends_and_the_byte_order_mark_stay() {
    check("a=1;\r\n\r\n\r\n// x\r\nb=[1,\r\n2];\r\n", "a = 1;\r\n\r\n// x\r\nb = [1,\r\n     2];\r\n");
    check("\u{feff}a=1;", "\u{feff}a = 1;\n");
    check("", "");
    check(" \n\n", "");
}

#[test]
fn edits_cover_only_white_space() {
    let source = "a=1;  cube( a );\n";
    for edit in format(source).unwrap() {
        assert!(source[edit.from..edit.to].trim().is_empty() && edit.text.trim().is_empty(), "{edit:?}");
    }
    assert_eq!(format("a = 1;\n"), Ok(Vec::new()));
}

#[test]
fn source_with_syntax_errors_is_left_alone() {
    let problem = format("cube( 1 );\ncube(1;\nsphere( 2 );").unwrap_err();
    assert_eq!(problem.to_string(), "line 2: Syntax error: expected ',' or ')', found ';'");
}
