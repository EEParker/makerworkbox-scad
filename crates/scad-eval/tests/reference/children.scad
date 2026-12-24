module a() { b() { children(); echo($children); } } module b() { echo("b", $children); children(); } a() { cube(1); cube(2); }
module none() { children(); } none(); none() {} module one() children(0); one() sphere(1); one();
function f(a, b = a) = b; echo(f(1)); function g(a, b = 2) = [a, b]; echo(g(), g(b = 1), g(1, 2));
module d(a, b = a) { echo(a, b); } d(1); module s(a) { a = 5; echo(a); } s(1);
module sp($x = 3) { t(); } module t() { echo($x); } sp(); sp(4); sp($x = 5);
echo([for (i = [0:2]) each [i, i]], [each undef], [for (i = 0; i < 3; i = i + 1) i], [for (i = 0, s = 0; i < 4; i = i + 1, s = s + i) s]);
echo(let ($q = 4) t2()); function t2() = $q; h = function (n) n <= 0 ? 0 : 1 + h(n - 1); echo(h(5));
v = [1, 2, 3]; echo([for (x = v, y = v) if (x < y) [x, y]], [for (x = v) if (x == 1) "one" else if (x == 2) "two" else "many"]);
if (len(v) > 2) { w = 3; cube(w); } else sphere(1);
for (i = [0:2]) if (i == 1) translate([i, 0, 0]) cube(1);
echo(str("x = ", 1, [1, "a"], undef), $fn, $parent_modules);
module m2() { echo($parent_modules, parent_module(0)); n2(); module n2() { echo($parent_modules, parent_module(0), parent_module(1)); } } m2();
translate([1, 0, 0]) { rotate([0, 0, 90]) { cube(1); } sphere(2); }
{ cube(1); { cube(2); } } union() { { cube(3); } }
color("red") { cube(1); color("blue") cube(2); }
