function sum(n,acc=0)= n==0 ? acc : sum(n-1,acc+n);      // tail
function nt(n)= n==0 ? 0 : 1+nt(n-1);                     // non-tail
echo(sum(100000), nt(1000));
function even(n)= n==0?true:odd(n-1); function odd(n)= n==0?false:even(n-1);
echo(even(50001));
function viaLet(n,a=0)= let(b=a+1) n==0?b:viaLet(n-1,b); echo(viaLet(50000));
function viaAssert(n)= assert(n>=0) n==0?"ok":viaAssert(n-1); echo(viaAssert(20000));
fact=function(n) n<=1?1:n*fact(n-1); echo(fact(10));
Y=function(self,n) n==0?0:self(self,n-1); echo(Y(Y,20000));
