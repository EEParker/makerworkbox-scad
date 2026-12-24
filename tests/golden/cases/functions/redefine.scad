function g()=1; function g()=2; echo(g());
module r(){echo("r1");} module r(){echo("r2");} r();
module outer(){ module inner(){echo("inner");} function h()=5; inner(); echo(h()); } outer();
inner();
module cube(s){echo("user cube overrides builtin",s);} cube(3);
