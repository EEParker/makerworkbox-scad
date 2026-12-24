// Overall width
width = 10; // [5:0.5:50]
/* [Shape] */
// pick one
shape = "cube"; // [cube:Cube, sphere:Ball, cyl]
n = 3; // [1,2,3]
lbl = "txt"; // 8
flag = true;
vec = [1,2,3]; // [0:1:9]
maxed = 5; // 20
/* [Hidden] */
hid = 1;
/* [Global] */
g = 2;
expr = 1+1; // not a parameter
echo(width,shape,n,lbl,flag,vec,maxed,hid,g,expr); cube(width);
module x(){} 
after = 9; // not shown: after first module
