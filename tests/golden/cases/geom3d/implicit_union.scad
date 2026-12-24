cube(1); translate([0.5,0,0]) cube(1); for(i=[0:2]) translate([5+2*i,0,0]) cube(1); module k(){children();} k(){cube(1);sphere(1);}
