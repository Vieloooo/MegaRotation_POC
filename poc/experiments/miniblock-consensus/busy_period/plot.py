"""Plot the continuing 100/s input through the two-second 128-KiB burst."""
from bisect import bisect_right
from pathlib import Path
import tempfile
import matplotlib.pyplot as plt
from run import compile_schedule, run, WARM, STEP


def main():
    fig,(q,lat)=plt.subplots(2,1,figsize=(8,5.2),sharex=True,layout='constrained'); k=2;peak=200
    sizes=[4]*WARM+[128]*peak+[4]*800
    with tempfile.TemporaryDirectory() as tmp:
        exe=compile_schedule(Path(tmp))
        for label,rate,switches,color in [('1 Gbit/s',1,[],'#9c4539'),('10 Gbit/s',10,[],'#176869'),('10 to 1 during burst',10,[(WARM*STEP,1),((WARM+peak)*STEP,10)],'#435d9b')]:
            due=run(exe,'simplex','split',k,rate,sizes,switches);indices=range(WARM-50,WARM+820)
            times=[(i-WARM)*STEP/1000 for i in indices];waiting=[i+1-k*bisect_right(due,i*STEP) for i in indices]
            q.plot(times,waiting,label=label,color=color,lw=1.5)
            # One maximum within each batch makes the K=2 fill sawtooth legible.
            even=[i for i in indices if i%k==0];lat.plot([(i-WARM)*STEP/1000 for i in even],[due[i//k]-i*STEP for i in even],color=color,lw=1.5)
    q.set_title('128 KiB/mini for two seconds · 8+7 replicas · Simplex · K=2',loc='left');q.set_ylabel('Sealed minis awaiting\nall replicas');q.legend(frameon=False,fontsize=9)
    lat.set_ylabel('First mini of each batch:\nseal to all replicas (ms)');lat.set_xlabel('Virtual seconds from burst start');lat.axhline(50,color='gray',ls=':',lw=1)
    for a in (q,lat):a.axvspan(0,2,alpha=.11,color='orange');a.grid(axis='y',alpha=.18);a.spines[['top','right']].set_visible(False);a.set_ylim(bottom=0)
    fig.savefig(Path(__file__).with_name('burst-recovery.png'),dpi=160);plt.close(fig)

if __name__=='__main__': main()
