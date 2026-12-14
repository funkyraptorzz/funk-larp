'use strict';
// Flat teal calligraphic ribbon over a matte slate ground. Hard edges only: no blur, no glow, no gradient.
// Three spines sweep across the canvas; each carries a bundle of tapered strands. Near the middle of a
// spine the strands merge into one bold band, toward its ends they peel off into crisp parallel lines.
// Spine points are normalised to the canvas (u across, v down), widths are in units of canvas height.
const GROUND='#172029',SWIRL='#131b22',TEAL='#14c2a3';
const spines=[
 // Main S-sweep: rises from the lower left, turns, leaves at the top right.
 {p:[.10,1.12, .64,.98, .30,-.04, 1.0,-.1],w:.082,n:8,ph:0},
 // Lower swoop: enters mid-left, dives and runs out to the right.
 {p:[.10,.58, .40,.30, .56,1.0, 1.04,.66],w:.058,n:6,ph:2.1},
 // Upper thin sweep, a quieter counter-line.
 {p:[.24,-.06, .30,.34, .70,.54, 1.04,.20],w:.04,n:5,ph:4.3}
];
const STEPS=72;
let frame=0,elapsed=0,previous=0,due=0;
const paper=document.querySelector('#static'),screenCanvas=document.querySelector('#scene'),hero=document.querySelector('.hero');
const base=paper.getContext('2d',{alpha:false}),ink=screenCanvas.getContext('2d');
const smooth=x=>x*x*(3-2*x);
function bez(p,t,out){
 const u=1-t,a=u*u*u,b=3*u*u*t,c=3*u*t*t,d=t*t*t;
 out[0]=a*p[0]+b*p[2]+c*p[4]+d*p[6];
 out[1]=a*p[1]+b*p[3]+c*p[5]+d*p[7]
}
// One strand: a closed polygon between its two edges, tapering to a point at both ends.
function strand(s,k,pts,w,h,t0){
 const side=k%2?1:-1,rank=Math.ceil(k/2);
 const width=k?s.w*h*(.34/rank+.04):s.w*h;
 const left=[],right=[],c=[0,0],c2=[0,0];
 for(let i=0;i<=STEPS;i++){
  const t=i/STEPS;
  bez(pts,t,c);bez(pts,Math.min(1,t+.004),c2);
  let dx=c2[0]-c[0],dy=c2[1]-c[1];
  if(t>.996){bez(pts,t-.004,c2);dx=c[0]-c2[0];dy=c[1]-c2[1]}
  const L=Math.hypot(dx*w,dy*h)||1,nx=-dy*h/L,ny=dx*w/L;
  const env=Math.pow(Math.sin(Math.PI*Math.pow(t,.9)),.85);
  const swell=1+.28*Math.sin(6.28*(1.3*t+k*.21)-t0*.35+s.ph);
  const hw=width*env*swell/2;
  const fan=.5+.5*Math.pow(Math.abs(2*t-1),1.25);
  const off=k?side*s.w*h*(.5+.4*rank)*fan:0;
  const px=c[0]*w,py=c[1]*h;
  left.push(px+nx*(off+hw),py+ny*(off+hw));
  right.push(px+nx*(off-hw),py+ny*(off-hw))
 }
 ink.beginPath();
 ink.moveTo(left[0],left[1]);
 for(let i=2;i<left.length;i+=2)ink.lineTo(left[i],left[i+1]);
 for(let i=right.length-2;i>=0;i-=2)ink.lineTo(right[i],right[i+1]);
 ink.closePath();ink.fill()
}
function paint(){
 const w=screenCanvas.width,h=screenCanvas.height,t=elapsed/1000;
 ink.setTransform(1,0,0,1,0,0);
 ink.clearRect(0,0,w,h);
 ink.fillStyle=TEAL;
 spines.forEach((s,si)=>{
  // Control points drift slowly and out of step so strands of one bundle keep their order.
  const pts=s.p.map((v,i)=>v+(i%2?.018:.012)*Math.sin(t*(.21+.05*((i+si)%4))+i*1.7+s.ph));
  for(let k=0;k<s.n;k++)strand(s,k,pts,w,h,t)
 })
}
function resize(){
 if(hero.hidden)return;
 for(const canvas of [paper,screenCanvas]){
  const r=canvas.getBoundingClientRect(),scale=Math.min(2,Math.max(1.75,devicePixelRatio),3200/r.width,Math.sqrt(3000000/(r.width*r.height)));
  canvas.width=Math.round(r.width*scale);canvas.height=Math.round(r.height*scale)
 }
 // Matte ground with faint tonal swirls, rendered once per resize.
 const w=paper.width,h=paper.height;
 base.setTransform(1,0,0,1,0,0);
 base.fillStyle=GROUND;base.fillRect(0,0,w,h);
 base.setTransform(w/1200,0,0,h/440,0,0);
 base.strokeStyle=SWIRL;base.lineCap='round';
 for(let i=0;i<18;i++){
  const n=i*8+9*Math.sin(i*.96);
  base.lineWidth=[1.5,3,1,6,2,1,2][i%7];
  base.beginPath();
  base.moveTo(280+n*2,-70);
  base.bezierCurveTo(660+n*2,77,102+n*2,254+n,470+n*1.5,255+n*.7);
  base.bezierCurveTo(890,256+n*.7,814,510,1260,128+n);
  base.stroke();
  base.beginPath();
  base.moveTo(-50,410+n);
  base.bezierCurveTo(300,220+n,635,677+n,915+n,420-n*.18);
  base.bezierCurveTo(1050+n,300-n*.25,1165,372+n*.9,1280,200+n);
  base.stroke()
 }
 paint()
}
function tick(t){
 if(t>=due){
  elapsed+=Math.min(100,t-previous);previous=t;
  due=Math.max(due+1000/30,t+1000/60);
  paint()
 }
 frame=requestAnimationFrame(tick)
}
function ribbon(run){
 cancelAnimationFrame(frame);frame=0;
 if(run){previous=performance.now();due=previous+1000/30;frame=requestAnimationFrame(tick)}
}
