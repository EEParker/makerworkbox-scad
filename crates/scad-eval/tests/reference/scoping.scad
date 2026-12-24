use <lib.scad>
$zz = 4; lm(); echo(lf(1), libv, $fn); $fn=12; lm(); lm($fn=5); lm($zz=7);
a = b; b = 3; echo(a,b); c = 1; module q() { echo(c, d); d = 5; e=c; c = 9; echo(e,c); } q();
module r(n) { echo($children, $parent_modules, parent_module(0)); children(0); children([0:1]); children([1,0]); children(5); children(-1); } r(1) { cube(1); cube(2); cube(3); }
module w() { $v = 3; children(); } w() { echo($v); $v = 8; echo($v); } w() for(i=[1:2]) echo(i,$v);
module nochild() {} nochild(); group() { cube(4); } union() {} union(); difference() { cube(1); } intersection() {cube(1); sphere(1);}
if (false) cube(); if(true) {} if ("") cube(7); else cube(8);
let(x=5) cube(x); let(x=5,y=x) { echo(x,y); } assert(true) cube(6); echo("x") cube(5);
echo(a=1,"b",c=[1]); echo(); 
function rec(n) = n<=0 ? 0 : 1+rec(n-1); echo(rec(50)); function tail(n,a=0) = n<=0 ? a : tail(n-1,a+1); echo(tail(100000));
echo($fn,$fa,$fs,$t,$vpr,$vpt,$vpd,$vpf,$preview,$children); echo($undefd);
sphere(d=4); sphere(r=1,d=4); sphere(-1); sphere("a"); sphere($fn=6); cylinder(); cylinder(5,2); cylinder(5,2,1); cylinder(h=5,d=2); cylinder(h=5,d1=2,d2=3,center=true); cylinder(r=3,h=1,r1=1); cube(); cube(-1); cube("a"); cube([1,2]); cube(size=3,center=true); circle(); circle(-1); square([1,2],true); polygon([[0,0],[1,0],[1,1]],[[0,1,2]],convexity=3); polygon(); polygon([[1]]); 
translate() cube(); translate(1) cube(); translate([1,2]) cube(); translate([1,2,3,4]) cube(); translate("a") cube(); rotate(90) cube(); rotate([90,0]) cube(); rotate([1,2,3]) cube(); rotate("a") cube(); rotate(30,[0,0,0]) cube(); scale([2,3]) cube(); scale(0) cube(); scale("a") cube(); mirror([1,1]) cube(); mirror([0,0,0]) cube(); mirror() cube(); multmatrix([[1,0,0,5],[0,1,0]]) cube(); multmatrix() cube(); multmatrix([[1,2,3,4],[0,1,0,0],[0,0,1,0],[0,0,0,2]]) cube();
color("#f00") cube(); color("#ff000080") cube(); color("nocolor") cube(); color([1,2,3]) cube(); color([1,0]) cube(); color("Blue") cube(); color() cube(); color(alpha=.5) cube(); color("red",2) cube(); color([1,0,0,.2],.5) cube(); color("transparent") cube(); color("#f") cube(); color("ReD") cube();
