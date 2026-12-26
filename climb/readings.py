"""Loudness and tone readings for the tests. Everything is compared at matched loudness."""
import subprocess
import numpy as np
from scipy.signal import lfilter, stft
SR=48000
def rd(p,a=None,d=None):
    c=["ffmpeg","-v","error"]+(["-ss",str(a)] if a is not None else [])+(["-t",str(d)] if d else [])+["-i",p,"-f","f32le","-ac","2","-ar",str(SR),"-"]
    return np.frombuffer(subprocess.run(c,capture_output=True,check=True).stdout,np.float32).reshape(-1,2).astype(np.float64)
def kw(x):
    # K-weighting at 48 kHz (BS.1770)
    y=lfilter([1.53512485958697,-2.69169618940638,1.19839281085285],[1,-1.69065929318241,0.73248077421585],x,axis=0)
    return lfilter([1,-2,1],[1,-1.99004745483398,0.99007225036621],y,axis=0)
def lufs(x):
    y=kw(x); n=int(.4*SR); h=n//4; e=np.array([(y[i:i+n]**2).mean(0).sum() for i in range(0,len(y)-n+1,h)]); l=-0.691+10*np.log10(e+1e-12)
    g=l>-70; g&=l>(-0.691+10*np.log10(e[g].mean())-10); return -0.691+10*np.log10(e[g].mean())
def match(x,t=-14): return x*10**((t-lufs(x))/20)
EDGES=np.array([20,60,120,200,300,400,510,630,770,920,1080,1270,1480,1720,2000,2320,2700,3150,3700,4400,5300,6400,7700,9500,12000,15500])
def bands(X,f): return np.stack([(np.abs(X[(f>=a)&(f<b)])**2).sum(0) for a,b in zip(EDGES,EDGES[1:])])
def spec(x,n=1024,h=256):
    f,t,L=stft(x[:,0],SR,'hann',n,n-h); _,_,R=stft(x[:,1],SR,'hann',n,n-h); return f,L,R
