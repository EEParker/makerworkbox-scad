s="aé漢😀z";
echo(s, len(s), s[0], s[1], s[2], s[3], s[4], s[5], s[-1]);
echo([for(c=s) c]);
echo([for(c=s) ord(c)]);
echo(chr(65), chr([72,105]), chr([65:70]), chr(128512), chr(-1), chr(0), len(chr(0)));
echo(ord("é"), ord(""), ord("abc"));
echo("tab\there", "nl\nx", "q\"q", "back\\slash", "\x41\x07", "\u00e9", "\U01f600");
echo(str("q\"q"), ["q\"q\n"]);
echo("line1
line2");
echo("a"<"b","B"<"a","abc"<"abd","é">"z","a"=="a", "10"<"9");
echo(search("é","aéé",0), search("漢",s), search("z",s));
echo("abc"[1.7], "abc"[1.2], "abc"["x"], "abc".x);
echo("a"+"b", "a"*2, -"a", !"", !"a", "");
