echo("global before", a);      // last assignment wins, whole scope
a=1;
b=a+1;                          // sees final a, but evaluated at FIRST position of a
a=5;
echo(a,b);
c=d; d=7; echo(c,d);            // order matters: d undefined when c evaluated
module m(){ echo("in m",z); z=1; z=2; echo("in m2",z);} m();
if(true){ a=99; echo("inner",a);} echo("outer",a);
{ q=3; echo("brace scope q",q);} echo("q leaks", q);
module p(x=a){ echo("default",x); x=8; echo("literal overrides param",x);} p(3);
function f(x)=x+a; echo(f(1));
echo(let(a=100) f(1));          // lexical, not dynamic
for(i=[0:1]){ k=i*2; echo(k);}
union(){ w=4; echo(w); }
