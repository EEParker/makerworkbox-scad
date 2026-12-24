module a() { b(); } module b() { echo($parent_modules, parent_module(0), parent_module(1)); children(); } a();
module p() { %children(); #cube(1); *cube(2); } p() cube(3);
render() { cube(1); translate([1,0,0]) cube(1); }
module nested() { module inner() { cube(1); } inner(); function h(x)=x+1; echo(h(1)); } nested();
if (undef) cube(1); for (i=[0:1]) for (j=[0:1]) translate([i,j,0]) cube(.5);
function fact(n) = n <= 1 ? 1 : n * fact(n-1); echo(fact(20));
echo([for (a=[1,2,3]) if (a!=2) a], [for (a=[1:3]) let(b=a*a) b], [each [1,2], each [3:5], each "ab", each 7], [for (i=0,j=1;i<3;i=i+1,j=j*2) [i,j]]);
s = "héllo"; echo(s[1], len(s), [for (c=s) c]); echo(str(1.0, true, undef, [1.5], "x"));
echo(PI, 1/3*3==1, 0.1+0.2==0.3, floor(2.9999999999), 7%-3, -7%3, 2^-1, 2^0.5, (-8)^(1/3));
assert(1==1); assert(true, "msg") cube(1);
x = assert(true) 5; echo(x); y = echo("in expr", x) 6; echo(y); z = let(q=2) q*x; echo(z);
echo(is_function(sin)); 
multmatrix([[1,0,0,1],[0,1,0,2],[0,0,1,3]]) sphere(1); echo(version());
echo("a" < "B", [1,2] < 3, "abc" == "abc", [1,[2]] == [1,[2]], [1,2]!=[2,1]);
