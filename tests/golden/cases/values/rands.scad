echo(rands(0,1,5,42));
echo(rands(0,1,2));          // continues seeded stream
echo(rands(0,1,3,42)==rands(0,1,3,42));
echo(rands(10,0,3,1), rands(5,5,2,1), rands(-1,1,3,1.5), rands(0,1,2,-7), rands(0,1,0,3));
echo(rands(0,1,2.7,42));
echo(floor(rands(0,1000000000,1,0)[0]), floor(rands(0,1000000000,1,1e10)[0]), floor(rands(0,1000000000,1,0.1)[0]));
echo(rands(0,1,"a"), rands(0,1), rands(0,1/0,1,1));
