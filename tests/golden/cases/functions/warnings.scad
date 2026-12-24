cube("a"); cube([1,2]); cube([1,-1,1]); cube(-1); sphere(-1); sphere(r="x"); cylinder(h=1,r=1,d=3); cylinder(r1=1,h=-1);
circle(r=1,d=4); square([1]); translate("a") cube(1); translate([1]) cube(1); rotate("a") cube(1); scale([0,1,1]) cube(1); scale("q") cube(1);
color("nocolor") cube(1); color([2,0,0]) cube(1); color("#ff00zz") cube(1); mirror([0,0,0]) cube(1);
polygon([[0,0],[1,0]]); polygon("a"); polyhedron(points=[[0,0,0]],faces=[[0,1,2]]); linear_extrude(height=-1) square(1); linear_extrude(5) cube(1);
offset(r=1,delta=2) square(1); resize("a") cube(1); multmatrix("a") cube(1); $fn=-3; sphere(1); circle(1,$fs=0); circle(1,$fa=0);
import("nosuch.stl"); surface("nosuch.dat"); children(); rotate_extrude() translate([-1,0]) square(2);
cube(1){sphere(1);} union(1) cube(1); echo(undefvar); text(5); hull(); for(i=5) cube(i); render() ; intersection_for(i=[0:1]) cube(i+1);
