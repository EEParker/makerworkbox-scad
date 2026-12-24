// number formatting: 6 significant digits, exponent rules, trailing zeros
echo(1,1.0,0.1,1/3,2/3,100000,999999,1000000,1234567,12345678.9);
echo(0.1+0.2, 1e5, 1e6, 1e7, 1e10, 1e20,1e21,1e22, 123456789012);
echo(0.001,0.0001,0.00001,0.000001,0.0000001,0.00012345678);
echo(-0, 0*-1, 1/0, -1/0, 0/0, 5e-300);
echo(1.5e300*1e10, 999999.5, 9999995, 0.9999995, 0.99999949);
echo(str(1/3), str([1/3, 1e6, "a", [true, undef]]), str("a","b",1), str());
echo(0x10, 0xff, 0xFFFFFFFFFFFFFFFF, .5, 5., 1e3, 1E-3);
echo(9007199254740993);
echo(PI, PI*1e6, PI*1e-6);
