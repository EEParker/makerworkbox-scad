module all(){children();} module pick(i){children(i);} 
all(){cube(1); translate([3,0,0]) cube(1);} 
pick(1){cube(1); translate([0,5,0]) sphere(1);} pick([0,1]){translate([9,0,0])cube(1);translate([12,0,0])cube(1);} pick([0:1]){translate([0,9,0])cube(1);translate([0,12,0])cube(1);}
pick(5){cube(1);} pick(-1){cube(1);} pick("a"){cube(1);}
