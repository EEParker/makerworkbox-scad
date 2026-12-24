module a(x){ b(x+1); } module b(y){ assert(y<2,str("too big: ",y)); cube(y);} 
echo("before"); a(0); a(5); echo("after");
