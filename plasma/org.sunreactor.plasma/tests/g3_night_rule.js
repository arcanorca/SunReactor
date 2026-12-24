// G3 probe: node g3_night_rule.js (from anywhere).
const fs=require('fs');process.chdir(__dirname+'/../package/contents/ui/skins');
for (const [f,name] of [['hackergreen/Forecast.qml','isNight'],['terminal/Forecast.qml','nightAt'],['wii/Forecast.qml','isNight']]) {
  const src=fs.readFileSync(f,'utf8'); const i=src.indexOf('function '+name+'('); let d=0,j=src.indexOf('{',i);
  for(let k=j;k<src.length;k++){ if(src[k]=='{')d++; if(src[k]=='}'&&--d==0){ j=k+1; break; } }
  const rise=Date.UTC(2026,11,24,7,13)/1000, set=Date.UTC(2026,11,24,18,38)/1000;
  const fn=new Function('client','return '+src.slice(i,j))({sunriseEpochS:rise,sunsetEpochS:set});
  console.log(f,'tomorrow 10:00 drawn as night:',fn(Date.UTC(2026,11,25,10,0)/1000));
}
