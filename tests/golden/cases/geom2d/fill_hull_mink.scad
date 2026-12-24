fill() difference(){square(10);translate([2,2])square(3);} translate([20,0]) hull(){circle(2,$fn=12);translate([10,5])square(2);} translate([50,0]) minkowski(){square(5);circle(1,$fn=8);}
