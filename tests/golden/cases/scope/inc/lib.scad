libvar=10; ov=1; dep=ov+1; $libspecial=77;
function libf()=libvar; function ovf()=[ov,dep];
module libm(){ echo("libm",libvar,ov,dep,$libspecial,$callspecial); }
echo("lib top-level echo"); cube(1);
include <sub/nested.scad>
