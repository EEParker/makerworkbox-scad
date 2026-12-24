x=3; if(x==3) cube(1); else sphere(1); if(x==4) cube(2); else if(x==3) translate([5,0,0]) cube(2); else cube(3);
if(false) cube(1); for(i=[0:2]) translate([0,5*i,5]) cube(1); intersection_for(a=[0:45:90]) rotate(a) cube([4,4,1],center=true);
