import os
"""Builds src/glyphs.bin from the saved pictures: 10 middle numerals (A to 10), then J, Q, K corners and the Joker column.
Each is 8-bit, dark ink = high. Run from the project folder: python tools/glyphs.py"""
import cv2,numpy as np,sys
sys.path.insert(0,'tools')
from cards import *
MID=(36,32,48,56)      # x y w h on a 120 x 170 card
CORNER=(4,4,14,20)
COLUMN=(1,3,16,82)
def ink(c): return 255-c.min(2).astype(np.float32)
def cut(p,b): x,y,w,h=b; return p[y:y+h,x:x+w]
def norm(t):
    t=cv2.GaussianBlur(t,(3,3),0); t=t-np.percentile(t,20); return np.clip(t/np.percentile(t,99)*255,0,255)
def sources():
    im={i:load(i) for i in range(1,7)}; f={}
    opp4=[flat(im[4],q) for q in opp]; h3=[flat(im[3],q) for q in hand]; h1=[flat(im[1],q) for q in hand]
    end=[flat(im[5],board(r)).astype(np.float32) for r in range(13)]
    f[0]=h3[1]; f[1]=flat(im[4],board(1)); f[2]=end[2]; f[3]=h3[2]; f[5]=h1[3]; f[6]=flat(im[4],board(6)); f[8]=h3[3]; f[9]=flat(im[4],board(9))
    mid={r:norm(cut(ink(c),MID)) for r,c in f.items()}
    # No real 5 or 8 yet, so take the pale numerals printed on the empty slots. Squeezed and
    # thickened like this, they match the real cards at 0.95 or better on seven other ranks.
    for r in (4,7):
        g=flat(im[1],board(r)).min(2).astype(np.float32); g[:58]=0; g[112:]=0; g[:,:36]=0; g[:,84:]=0
        ys,xs=np.nonzero(g>120); s=np.where(g>70,g,0)[ys.min()-1:ys.max()+2,xs.min()-1:xs.max()+2]
        s=cv2.resize(s,(int(s.shape[1]*.85),44)); s=s*.6+cv2.dilate(s,np.ones((3,3)))*.4
        t=np.zeros((56,48),np.float32); ox=(48-s.shape[1])//2; t[6:50,ox:ox+s.shape[1]]=s; mid[r]=norm(t)
    king=flat(cv2.imread('tests/frames/8.png'),hand[1])   # letters only: the card's edge must stay out
    low={10:norm(cut(ink(opp4[3]),CORNER)),11:norm(cut(ink(flat(im[4],hand[0])),CORNER)),12:norm(cut(ink(king),CORNER))}
    joker=norm(cut(ink(flat(im[4],board(7))),COLUMN))
    return mid,low,joker
def ncc(a,b): a=a-a.mean(); b=b-b.mean(); return float((a*b).sum()/np.sqrt((a*a).sum()*(b*b).sum()+1e-6))
def seek(p,b,t,dx,dy):
    x,y,w,h=b; P=np.pad(p,12,mode='edge')[y+12-dy:y+12+dy+h,x+12-dx:x+12+dx+w]
    return float(cv2.matchTemplate(P.astype(np.float32),t.astype(np.float32),cv2.TM_CCOEFF_NORMED).max())
def read(card,mid,low,joker):
    p=cv2.GaussianBlur(ink(card),(3,3),0)
    s={r:seek(p,MID,t,6,10) for r,t in mid.items()}; c={r:seek(p,CORNER,t,3,8) for r,t in low.items()}; j=seek(p,COLUMN,joker,3,8)
    a={**s,**c,13:j}; o=sorted(a.items(),key=lambda k:-k[1])
    return o[:3]
def art():      # the whole Joker, small, for when the pointer hides its corner
    c=flat(load(4),board(7)); return norm(cv2.resize(ink(c)[14:158,18:102],(42,72),interpolation=cv2.INTER_AREA))
def words():    # PLAYING and WAITING, under the portraits
    g=lambda i,y: load(i)[y:y+36,138:312].min(2)
    return g(1,438),g(2,438)
def digits():
    from PIL import Image,ImageDraw,ImageFont
    f=ImageFont.truetype(os.environ['ROBOTO_BOLD'],96); out=[]
    for d in '0123456789':
        m=Image.new('L',(120,140)); ImageDraw.Draw(m).text((20,10),d,fill=255,font=f); out.append(np.asarray(m.crop(m.getbbox()).resize((16,24),Image.BOX)))
    return out
N=['A','2','3','4','5','6','7','8','9','10','J','Q','K','Jo']
if __name__=='__main__':
    mid,low,joker=sources()
    with open('src/glyphs.bin','wb') as f:
        for r in range(10): f.write(mid[r].astype(np.uint8).tobytes())
        for r in (10,11,12): f.write(low[r].astype(np.uint8).tobytes())
        f.write(joker.astype(np.uint8).tobytes())
        for x in (art(),*words(),*digits()): f.write(np.asarray(x).astype(np.uint8).tobytes())
    sheet=[cv2.copyMakeBorder(np.uint8(t),0,90-t.shape[0],0,60-t.shape[1],cv2.BORDER_CONSTANT,value=90) for t in [*[mid[r] for r in range(10)],*low.values(),joker]]
    cv2.imwrite('target/thumbs/glyphs.png',np.concatenate(sheet,1))
    show=lambda r:' '.join(f'{N[k]}:{v:.2f}' for k,v in r)
    for i in (1,2,3,4):
        im=load(i)
        print(i,'opp ',' | '.join(show(read(flat(im,q),mid,low,joker)) for q in opp)); print(i,'hand',' | '.join(show(read(flat(im,q),mid,low,joker)) for q in hand))
        print(i,'board',' | '.join(show(read(flat(im,board(r)),mid,low,joker)) for r in range(13)))
    from quads import quads
    for name,box,want in [('1dc9f40083fe59ba2e189d1df13a1629',(690,370,1240,490),'A 3 A A'),('53781a50ce2505f84f3532db832f75ca',(690,370,1240,490),'J Jo 3 K'),('1dc9f40083fe59ba2e189d1df13a1629',(0,530,400,680),'A'),('53781a50ce2505f84f3532db832f75ca',(560,530,1200,680),'5 8'),('ace481a4676ee13603a2debe150b6048',(780,200,1220,340),'upside 9 5 K A'),('ace481a4676ee13603a2debe150b6048',(200,420,1520,560),'A 5 8 9 J Q K'),('ace481a4676ee13603a2debe150b6048',(780,640,1250,830),'2 Q 7 3')]:
        im=cv2.imread(sys.argv[1]+'/'+name+'.png'); print('official want',want,'->',' | '.join(show(read(flat(im,q),mid,low,joker)) for _,q in quads(im,box,minarea=5000)))
