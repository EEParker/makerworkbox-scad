module L() polygon([[0,0],[10,0],[10,4],[4,4],[4,10],[0,10]]);
offset(r=1) L(); translate([20,0]) offset(r=-1) L(); translate([40,0]) offset(delta=1) L(); translate([60,0]) offset(delta=1,chamfer=true) L(); translate([80,0]) offset(r=1,$fn=16) L(); translate([100,0]) offset(delta=-1,chamfer=true) L();
