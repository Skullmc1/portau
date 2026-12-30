import cv2,glob,json,numpy as np
fs=sorted(glob.glob('captures/*.png')); im=[cv2.imread(f) for f in fs]
def quads(img,box,lo=90,minarea=9000):
    l,t,r,b=box; c=img[t:b,l:r].astype(int)
    m=((c.min(2)>lo)&(c[:,:,2]-c[:,:,1]>8)).astype(np.uint8)*255
    m=cv2.morphologyEx(m,cv2.MORPH_CLOSE,np.ones((9,9)))
    out=[]
    for k in cv2.findContours(m,cv2.RETR_EXTERNAL,cv2.CHAIN_APPROX_NONE)[0]:
        if cv2.contourArea(k)<minarea: continue
        h=cv2.convexHull(k); q=None
        for e in np.linspace(.01,.12,40):
            a=cv2.approxPolyDP(h,e*cv2.arcLength(h,True),True)
            if len(a)==4: q=a[:,0]+[l,t]; break
        if q is None: continue
        q=q[np.argsort(q[:,1])]; top=q[:2][np.argsort(q[:2,0])]; bot=q[2:][np.argsort(q[2:,0])]
        out.append((int(cv2.contourArea(k)),[*map(list,map(lambda p:[int(p[0]),int(p[1])],[top[0],top[1],bot[1],bot[0]]))]))
    return sorted(out,key=lambda o:o[1][0][0])
if __name__=="__main__":
  for name,i,box in [('opp',1,(850,280,1750,480)),('opp',2,(850,280,1750,480)),('board',3,(100,500,2450,880)),('board',4,(100,500,2450,880)),('hand',3,(800,980,1760,1360)),('hand',4,(800,980,1760,1360)),('hand',1,(800,980,1760,1360))]:
      print(name,i); [print('  ',q) for q in quads(im[i],box)]
