use <inc/lib.scad>
ov=50; $callspecial=5;
echo(libvar); echo(libf(), ovf()); libm(); nm();
module libf2(){} 
use <inc/missing.scad>
include <inc/missing2.scad>
