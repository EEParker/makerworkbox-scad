t=[["a",1],["b",2],["c",3],["a",4],["b",5]];
echo(search("a",t), search("ab",t,0), search("abz",t,1), search("a",t,2), search("x",t), search("xa",t));
echo(search(2,t,1,1), search([2,9],t,1,1), search(["a"],t), search([3,3],[1,3,3,5]), search([3],[1,3,3,5],0));
echo(search("abc","xaybzc"), search("a","banana",0), search(undef,t));
echo(lookup(0,[[1,10],[3,30],[2,25]]), lookup(1.5,[[1,10],[3,30],[2,25]]), lookup(2.5,[[1,10],[3,30],[2,25]]), lookup(9,[[1,10],[3,30]]), lookup("a",[[1,2]]), lookup(1,[]));
echo(version()[0]>=2021, version_num()>20210000, len(version()));
echo(str("a",1,true,undef,[1,"b"],[0:2]), str(["a"]), str("a"));
echo(concat([1,2],[3]), concat([[1,2]],[[3]]), len(concat(1,2,3)));
echo(is_list("a"), is_num("1"), is_string("a"), is_bool(true), is_undef(undef));
