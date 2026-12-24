function f(a,b=2,c)=[a,b,c];
echo(f(), f(1), f(1,undef), f(c=3,1), f(1,a=9), f(b=5,1,2), f(1,2,3,4), f(z=1), f(a=1,a=2));
module m(a,b=2){echo(a,b);} m(); m(b=1,2); m(1,2,3); m(q=1); m($x=1);
nosuchmodule(); f(1);
module f(){echo("module f; separate namespace");} f();
f=5; echo(f, f(1));
