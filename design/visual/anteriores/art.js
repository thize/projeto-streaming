function draw(canvas,style){
 const c=canvas.getContext('2d'),w=canvas.width=1600,h=canvas.height=800
 let seed=81
 const rand=()=> (seed=seed*16807%2147483647)/2147483647
 function gradient(...colors){
  const g=c.createLinearGradient(0,0,0,h)
  colors.forEach((v,i)=>g.addColorStop(i/(colors.length-1),v))
  return g
 }
 function rect(color,x=0,y=0,a=w,b=h){c.fillStyle=color;c.fillRect(x,y,a,b)}
 function circle(x,y,r,color){c.beginPath();c.arc(x,y,r,0,7);c.fillStyle=color;c.fill()}
 if(style===1){
  rect(gradient('#f3faff','#daedff'))
  for(let i=0;i<155;i++){
   c.beginPath()
   c.moveTo(210,900+i)
   c.bezierCurveTo(750,-550+i*6,950,1160-i*7,1740,80-i*3)
   c.strokeStyle='hsla('+(195+i*.32)+',88%,55%,.68)'
   c.lineWidth=2;c.stroke()
  }
  return
 }
 const neon=style===2
 rect(neon?gradient('#180c40','#6029b8','#ff719f','#211951'):gradient('#0d1734','#584973','#ef8986','#ffbc85','#302752'))
 for(let i=0;i<800;i++)circle(rand()*w,rand()*440,rand()*1.6,'#ffffff88')
 const x=neon?830:1110,y=neon?377:352
 let glow=c.createRadialGradient(x,y,0,x,y,410)
 glow.addColorStop(0,'#ffad65cc');glow.addColorStop(1,'#ff755500');rect(glow)
 c.save();c.beginPath();c.arc(x,y,neon?215:117,0,7);c.clip()
 if(neon)for(let i=0;i<30;i++)rect('hsl('+(60-i*2)+',100%,70%)',0,150+i*16,w,Math.min(17,24-i*.8))
 else rect('#fff3cf')
 c.restore()
 if(neon){
  for(let j=0;j<3;j++)for(let i=0;i<w;){
   let a=24+rand()*100,b=565-rand()*(130+Math.abs(i-x)*.52)+j*55
   rect(['#862c97','#411572','#170f35'][j],i,b,a,700)
   rect('#ff69bb',i,b,a,2);rect('#25133e',i+a*.4,b-36,3,36)
   for(let u=i+6;u<i+a-6;u+=10)for(let v=b+10;v<600;v+=14)if(rand()<.28)rect(rand()<.5?'#ff83b2':'#996aff',u,v,5,4)
   i+=a+rand()*12
  }
  rect('#100c2a',0,600)
  c.strokeStyle='#8547eb';c.lineWidth=2;c.beginPath()
  for(let i=-22;i<=22;i++){c.moveTo(800+i*40,600);c.lineTo(800+i*180,800)}
  for(let i=0;i<12;i++){c.moveTo(0,600+i*i*2);c.lineTo(w,600+i*i*2)}
  c.stroke()
 }else{
  for(let j=0;j<6;j++){
   let color=['#bb6578','#924e71','#643e68','#382d53','#201f3c','#10162b'][j],n=0
   for(let i=0;i<w;i++){
    n=n*.97+(rand()-.5)*7
    let b=432+j*70- Math.abs(i-1020)*.24+65*Math.sin(i*.007+j*4)+23*Math.sin(i*.022+j)+n
    rect(color,i,b,1,800)
    if(j>2&&rand()<.14){
     let s=(rand()+.15)*(j-2)*35
     for(let k=0;k<s;k+=2){let r=k*(.08+rand()*.16);rect(color,i-r,b-s+k,2*r+1,4)}
    }
   }
  }
 }
 const data=c.getImageData(0,0,w,h)
 for(let i=0;i<data.data.length;i+=4){let n=rand()*10-5;for(let j=0;j<3;j++)data.data[i+j]+=n}
 c.putImageData(data,0,0)
}
const wallpapers=[0,1,2].map(i=>{let canvas=document.createElement('canvas');draw(canvas,i);return canvas.toDataURL('image/jpeg',.94)})

// Ilustrações vetoriais locais, com coordenadas em uma prancheta 1200 × 720.
function poster(id){
 const a=document.createElement('canvas'),c=a.getContext('2d')
 a.width=1500;a.height=900;c.scale(1.25,1.25)
 let seed=id*98
 const random=()=> (seed=seed*16807%2147483647)/2147483647
 const box=(f,x=0,y=0,w=1200,h=720)=>{c.fillStyle=f;c.fillRect(x,y,w,h)}
 function dot(f,x,y,r){c.beginPath();c.arc(x,y,r,0,7);c.fillStyle=f;c.fill()}
 function path(f,p,w){
 c.beginPath();for(let j=0;j<p.length;j+=2)c.lineTo(p[j],p[j+1])
 if(w){c.strokeStyle=f;c.lineWidth=w;c.stroke()}else{c.fillStyle=f;c.fill()}
 }
 function grad(g,fs){fs.forEach((f,i)=>g.addColorStop(i/(fs.length-1),f));return g}
 const sky=(...fs)=>box(grad(c.createLinearGradient(0,0,0,720),fs))
 const light=(x,y,r,...fs)=>grad(c.createRadialGradient(x,y,0,x,y,r),fs)
 function hills(f,y,h){
 let p=[0,720],n=0,t=random()*6
 for(let x=0;x<=1200;x+=2){
 n=n*.92+random()*6-3
 p.push(x,y+Math.sin(x/148+t)*h+Math.sin(x/46+t)*h*.31+n)
 }path(f,[...p,1200,720])
 }
 if(id===3){
 box('#060a19');box(light(840,400,640,'#3794ef','#0a1a48','#050919'))
 for(let j=0;j<1150;j++)dot('#d6eaff99',1200*random(),720*random(),random()**3*1.9)
 c.save();c.translate(864,417);c.rotate(-.38)
 function rings(start){
 for(let j=340;j<590;j+=1+random()*4){
 c.beginPath();c.ellipse(0,0,j,j*.23,0,start,start+Math.PI)
 c.strokeStyle='rgba(161,211,255,'+(random()*.5)+')';c.lineWidth=random()*4;c.stroke()
 }}
 rings(Math.PI)
 c.shadowColor='#66cdff';c.shadowBlur=36;dot('#abedff',0,0,290);c.shadowBlur=0
 dot(light(45,125,415,'#030519','#0a1647','#194790','#6ccbff'),0,0,288)
 c.save();c.clip()
 for(let j=0;j<350;j++)box('#a7ceff09',-340,random()*600-300,680,random()*3)
 c.restore();rings(0);c.restore()
 dot(light(618,149,42,'#ccfaff','#4970b1','#050928'),635,166,26)
 }
 if(id===4){
 box('#fc4526')
 for(let j=0;j<9;j++){
 c.beginPath();c.arc(610,360,82+j*55,-Math.PI*.82,Math.PI*.82)
 c.strokeStyle='#181816';c.lineWidth=29;c.stroke()
 }
 dot('#fffbee',610,360,51)
 }
 if(id===5){
 box('#081a19')
 for(let i=0;i<1200;i+=30){box('#34fec113',i,0,1,720);box('#34fec113',0,i,1200,1)}
 c.translate(600,360)
 for(let i=0;i<360;i+=2){c.rotate(Math.PI/90);box('#5ae7bd',0,318,1.5,i%10?6:18)}
 for(let i=1;i<=5;i++){c.beginPath();c.arc(0,0,60*i,0,7);c.strokeStyle='#44deaf66';c.lineWidth=2;c.stroke()}
 box('#56ffbf55',-360,0,720,1);box('#56ffbf55',0,-360,1,720)
 for(let i=0;i<120;i++){c.rotate(-.012);path('rgba(55,255,169,'+i/320+')',[0,0,300,0,300,5])}
 path('#64ffc1',[0,0,300,0],3)
 for(const [x,y] of [[0,0],[-90,-144],[105,158]]){dot('#47ffb633',x,y,30);dot('#7bffc7',x,y,10)}
 }
 if(id===6){
 sky('#ffe2cf','#ff998d','#e35287')
 for(const [x,y,r] of [[120,520,380],[1050,170,300],[220,65,152],[970,750,330],[1100,453,64],[380,295,50]]){
 dot(light(x-r*.36,y-r*.43,r*1.48,'#fffbdb','#ffbba3','#ff637d','#a12e63','#ffc69b'),x,y,r)
 }
 }
 if(id===7){
 box('#ffda00')
 c.translate(600,360);c.transform(1,0,-.32,1,0,0)
 for(let i=-11;i<=11;i++)for(let j=-6;j<6;j++)if((i+j)%2)box('#1c1d1f',i*80,j*80,80,80)
 box('#ffda00',-515,-240,1030,480)
 c.font='italic 1000 475px Arial';c.textAlign='center';c.fillStyle='#1c1d1f';c.fillText('01',0,171)
 }
 if(id===8){
 sky('#eee8da','#fff9ed');dot('#dc432b',673,265,172)
 hills('#d1d1be',395,80);hills('#949f91',490,65);hills('#475656',559,55)
 const ink='#202c2e'
 box(ink,808,140,5,300)
 for(let j=0;j<5;j++){
 let y=210+j*64,w=68+j*12
 box(ink,810-w*.55,y,w*1.1,77)
 path(ink,[810,y-38,810+w*.64,y-4,810+w,y-10,810+w*.81,y+11,810-w*.81,y+11,810-w,y-10,810-w*.64,y-4])
 for(let i=-1;i<=1;i++)box('#e4cb9c',806+i*22,y+14,7,16)
 }
 hills(ink,606,58)
 for(let j=0;j<9;j++){let x=270+random()*230,y=140+random()*110;path(ink,[x-13,y-5,x,y,x+12,y-8],2)}
 }
 if(id===9){
 box('#100d1e')
 for(let x=0;x<1200;x+=8){
 let h=8+(Math.sin(x*.009)**4*160+random()*70)*(1+Math.sin(x*.027)*.36)
 let f='hsl('+(180+x*.145)+',95%,67%)'
 box(f,x,360-h,4,h*2);box(f,x,340-h,4,4)
 }
 }
 if(id===10){
 sky('#77cddd','#ffeac8');dot('#fffae4',736,241,144)
 box('#17678a',0,427)
 for(let j=0;j<240;j++)box('#b0f3f45c',random()*1200,430+random()*285,random()*80,2)
 path('#143853',[0,720,0,493,164,468,353,351,514,393,634,521,826,559,936,720])
 path('#398579',[0,498,270,359,466,344,587,420,362,392])
 path('#fff1d2',[373,373,398,131,447,131,479,373])
 path('#ee553a',[387,240,393,188,454,188,461,240])
 box('#153954',384,121,76,14);box('#153954',397,68,52,58);box('#ffdb6f',407,79,32,36)
 path('#e44631',[380,70,423,38,463,70])
 path('#fff8db',[863,493,939,341,939,493,952,493,952,384,991,493])
 path('#152e44',[850,501,1000,501,971,520,879,520])
 }
 if(id===11){
 sky('#e0d8ff','#f8f6ff')
 function cube(x,y,s){
 path('#fffaff',[x-s,y,x,y-s*.52,x+s,y,x,y+s*.52])
 path('#9d89ff',[x-s,y,x,y+s*.52,x,y+s*1.6,x-s,y+s*1.08])
 path('#5736dc',[x+s,y,x,y+s*.52,x,y+s*1.6,x+s,y+s*1.08])
 }
 for(let i=-2;i<=2;i++)for(let j=-2;j<=2;j++)cube(600+(i-j)*151,400+(i+j)*79-225*Math.exp(-.58*(i*i+j*j)),143)
 }
 if(id===12){
 sky('#6399ef','#b1edff','#fffaca')
 for(let j=0;j<15;j++){
 let x=Math.floor(random()*75)*16,y=Math.floor(random()*17)*16
 box('#fffeeb',x,y,144,16);box('#fffeeb',x+48,y-16,64,16)
 }
 for(let j=0;j<4;j++)for(let x=0;x<1200;x+=12){
 let y=Math.floor((344+j*91+Math.sin(x/130+j*2)*74+Math.sin(x/52+j)*22)/12)*12
 box(['#6486b5','#367480','#65ac56','#ace165'][j],x,y,12,720-y)
 if(j===2&&random()<.23)for(let k=0;k<6;k++)box('#235b54',x-k*6,y-108+k*19,12+k*12,24)
 if(j===3&&random()<.5)box(random()<.4?'#fff8b8':'#629e44',x,y+random()*103,8,8)
 }
 box('#fff1c5',720,432,132,108);box('#763b37',766,480,36,60)
 for(let j=0;j<9;j++)box('#d34834',780-j*10,354+j*10,12+j*20,10)
 }
 return a.toDataURL('image/jpeg',.93)
}
for(let id=3;id<13;id++)wallpapers.push(poster(id))
