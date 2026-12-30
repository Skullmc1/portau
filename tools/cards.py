import cv2,glob,numpy as np
W,H=120,170
def board(r):  # slot r (0..12), corners in 2560x1440
    k=r-1
    return [[351+172.7*k,626],[478.5+172.7*k,626],[442+180.6*k,775],[307+180.6*k,775]]
# slot 0..3
opp=[[[917,322],[1047,322],[1034,457],[899,457]],[[1117,322],[1247,322],[1246,457],[1110,457]],[[1317,322],[1446,322],[1456,457],[1320,457]],[[1517,322],[1648,322],[1666,457],[1530,457]]]
hand=[[[842,1054],[1048,1031],[1064,1302],[853,1329]],[[1065,1028],[1272,1018],[1282,1292],[1063,1301]],[[1289,1017],[1493,1024],[1487,1301],[1278,1292]],[[1516,1029],[1718,1053],[1705,1331],[1484,1302]]]
def flat(img,q):
    M=cv2.getPerspectiveTransform(np.float32(q),np.float32([[0,0],[W,0],[W,H],[0,H]]))
    return cv2.warpPerspective(img,M,(W,H),flags=cv2.INTER_AREA)
fs=sorted(glob.glob('captures/*.png')); 
def load(i): return cv2.imread(fs[i])
if __name__=='__main__':
    rows=[]
    for i in (1,2,3,4):
        im=load(i)
        rows.append(np.concatenate([flat(im,q) for q in opp+hand+[board(r) for r in (0,1,5,6,7,8,9)]],1))
    d=np.clip(load(5).astype(float)*4,0,255).astype(np.uint8)
    a=[flat(d,board(r)) for r in range(13)]
    rows.append(np.concatenate(a+[a[0]*0]*2,1))
    cv2.imwrite('target/thumbs/flat.png',np.concatenate(rows))
