$s=1;
module show(){ echo("s=",$s, $t, $preview, $fn, $fa, $fs, $vpr, $vpt, $vpd, $vpf); }
module wrap($s=5){ show(); }
show(); wrap(); show($s=9); wrap($s=7);
module setin(){ $s=33; show(); } setin(); show();
function g()=$s; echo(g(), g($s=4), let($s=6) g());
module outer(){ $o=1; children(); } outer() echo("child sees $o", $o);
module noo(){ echo($undefined_special); } noo();
translate([0,0,0],$s=12) show();
module kids(){ echo("n",$children); for(i=[0:1:$children-1]) children(i); }
kids(){ cube(1); echo("x"); if(false) cube(2); for(i=[0:2]) cube(i+1); }
kids() ;
kids();
module pm(){ echo($parent_modules, parent_module(0), parent_module(1)); } module pw(){ pm(); children(); } pw() pm();
