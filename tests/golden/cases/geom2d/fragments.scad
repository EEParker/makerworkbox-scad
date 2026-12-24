// each circle becomes its own component; per-component vertex counts give the fragment rule
module c(i,r) translate([i*300,0]) circle(r=r);
c(0,1); c(1,10); c(2,100); c(3,0.1); $c=0;
translate([0,500]) { circle(10,$fn=3); translate([300,0]) circle(10,$fn=1); translate([600,0]) circle(10,$fn=4.2); translate([900,0]) circle(10,$fn=5.9); translate([1200,0]) circle(10,$fn=7);
translate([1500,0]) circle(10,$fs=0.5); translate([1800,0]) circle(10,$fa=5); translate([2100,0]) circle(10,$fa=5,$fs=0.5); translate([2400,0]) circle(10,$fa=0.001,$fs=5); translate([2700,0]) circle(10,$fn=2,$fa=1,$fs=1);}
