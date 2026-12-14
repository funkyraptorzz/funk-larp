'use strict';
// Flat teal vector ribbon, from the approved prototype. Draws at 30 FPS only while asked to.
// Paths in poster coordinates. Each row starts with a point followed by cubic
// Bézier segments. A zero width denotes a filled, tapering brush stroke.
const paths=[
 // Narrow loop at the top, folding back into the outer sweep.
 [0,56,-82, 162,-32,37,93,191,81, 65,83,166,-19,56,-82],
 [1,26,-76, 158,-4,40,107,184,94],
 [2,3,-50, 115,3,44,76,131,97],
 [0,306,-34, 270,55,78,2,105,78, 124,147,332,41,354,168, 349,46,124,91,126,63, 128,29,270,55,306,-34],
 [0,190,31, 138,44,132,81,214,78, 165,73,154,44,190,31],
 [1.1,164,37, 116,59,135,80,179,80],
 [1,206,30, 147,60,205,79,238,80],
 [1.5,241,22, 177,44,170,70,236,78],
 [0,318,-79, 295,38,190,43,326,96, 209,45,300,49,318,-79],
 [1,310,-72, 234,52,300,58,342,112],
 [1,260,17, 214,68,263,76,307,88],
 // Left fan, drawn in order from its upper lip to the fine underside.
 [0,-133,-76, 7,99,19,152,232,111, 12,167,-16,94,-133,-76],
 [1.1,-88,-99, 7,58,9,147,169,121],
 [2,-136,-68, 0,87,41,151,182,117],
 [0,-154,-36, -4,120,54,179,232,111, 32,164,13,116,-154,-36],
 [0,-105,271, 105,251,119,118,235,110, 346,102,379,285,130,353, 341,257,334,128,245,136, 148,144,122,270,-105,271],
 [0,-84,305, 139,274,144,133,236,120, 139,150,144,285,-84,305],
 [1,-68,312, 107,288,143,169,211,137],
 [0,-56,236, 160,206,127,111,253,110, 132,118,166,200,-56,236],
 [1.25,1,202, 105,213,147,132,198,121],
 [1.1,-40,227, 125,203,113,159,186,130],
 [1.3,-77,337, 123,301,100,214,209,141],
 // The inner hook and its long return strokes.
 [0,226,135, 344,131,290,268,150,299, 47,322,-30,314,-146,494, -35,331,47,323,155,305, 307,277,354,133,226,135],
 [1.15,211,155, 316,131,289,267,143,296, 7,323,-54,334,-140,451],
 [1.6,-95,483, 14,283,162,362,260,243],
 [0,-82,466, 28,289,158,369,267,245, 163,380,29,291,-82,466],
 [1.2,-61,466, 7,331,154,347,221,291],
 [0,-38,452, 34,327,133,377,229,290, 156,369,27,343,-38,452],
 [1,18,470, 84,340,185,368,271,265],
 [1.3,247,106, 365,104,371,264,181,329],
 [1,277,100, 371,117,359,237,281,283],
 // Main upward stream. Strands meet and separate along the outer turn.
 [0,47,471, 61,301,378,355,354,160, 348,106,311,70,363,-71, 320,64,357,99,363,164, 382,350,68,307,47,471],
 [1.1,70,465, 80,324,367,349,367,179],
 [0,68,459, 80,310,385,375,371,154, 366,83,363,2,438,-81, 389,25,398,74,394,162, 387,370,95,314,68,459],
 [1.4,444,-70, 355,83,459,227,323,307],
 [0,466,-70, 360,59,491,267,272,328, 454,249,337,62,466,-70],
 [1.25,469,-55, 367,79,502,229,306,321],
 [0,82,480, 38,328,213,377,328,304, 265,356,63,324,82,480],
 [1.4,91,483, 46,337,181,364,264,333],
 [0,179,357, 418,308,470,157,441,103, 423,64,424,5,499,-73, 426,17,443,48,453,90, 490,216,360,337,179,357],
 [1.25,484,-34, 395,78,528,127,374,265],
 [0,494,-48, 421,40,451,58,468,113, 484,168,432,218,414,239, 457,188,492,147,480,107, 462,54,422,51,494,-48],
 [1.35,511,-44, 413,65,521,62,480,148],
 [0,514,-30, 444,61,524,69,482,139, 517,65,447,52,514,-30],
 [0,250,343, 415,280,495,172,557,-81, 532,138,414,297,250,343],
 [1.4,314,320, 421,268,495,178,560,39],
 [0,295,327, 407,279,477,220,559,83, 498,194,419,286,295,327],
 [1.25,350,304, 424,276,496,214,566,108],
 [0,203,349, 97,369,68,432,173,499, 89,432,104,371,203,349],
 [1.4,157,361, 66,415,118,454,119,470]
];
let frame=0,elapsed=0,previous=0,due=0;
const paper=document.querySelector('#static'),screenCanvas=document.querySelector('#scene'),hero=document.querySelector('.hero');
const base=paper.getContext('2d',{alpha:false}),ink=screenCanvas.getContext('2d');
function paint(){
 const w=screenCanvas.width,h=screenCanvas.height,t=elapsed/1000;
 ink.setTransform(1,0,0,1,0,0);
 ink.clearRect(0,0,w,h);
 // Drift the control points as a continuous field to keep adjacent tips together.
 ink.setTransform(w/665,0,0,h/440,w*150/665,h*33/440);
 ink.fillStyle=ink.strokeStyle='#14c2a3';
 const dx=13*Math.sin(t*.38),dy=10*Math.sin(t*.47),sway=12*Math.sin(t*.29);
 function x(a,b){return a+dx+sway*(b-130)/200+13*Math.sin(b*.009+t*.55)}
 function y(a,b){return b+dy+10*Math.sin(a*.010-t*.43)+8*Math.sin(t*.64+b*.012)}
 for(const p of paths){
  ink.beginPath();ink.moveTo(x(p[1],p[2]),y(p[1],p[2]));
  for(let i=3;i<p.length;i+=6){
   const a=p[i],b=p[i+1],c=p[i+2],d=p[i+3],e=p[i+4],f=p[i+5];
   ink.bezierCurveTo(x(a,b),y(a,b),x(c,d),y(c,d),x(e,f),y(e,f))
  }
  if(p[0]){ink.lineWidth=p[0];ink.stroke()}else ink.fill()
 }
}
function resize(){
 if(hero.hidden)return;
 for(const canvas of [paper,screenCanvas]){
  const r=canvas.getBoundingClientRect(),scale=Math.min(2,Math.max(1.75,devicePixelRatio),3200/r.width,Math.sqrt(3000000/(r.width*r.height)));
  canvas.width=Math.round(r.width*scale);canvas.height=Math.round(r.height*scale)
 }
 // Matte underprint is rendered once per resize.
 const w=paper.width,h=paper.height;
 base.fillStyle='#1c252e';base.fillRect(0,0,w,h);
 base.setTransform(w/1200,0,0,h/440,0,0);
 for(let i=0;i<18;i++){
  const n=i*8+9*Math.sin(i*.96);
  base.strokeStyle=i%4?'#182028':'#151c24';
  base.globalAlpha=.72;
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
