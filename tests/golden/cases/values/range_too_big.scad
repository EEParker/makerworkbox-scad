for(i=[0:9999]) if(i==0) cube(); for(i=[0:10000]) if(i==1) translate([3,0,0]) cube();
echo(len([for(i=[0:99999]) i]));
echo([for(i=[0:10000000]) i]);
