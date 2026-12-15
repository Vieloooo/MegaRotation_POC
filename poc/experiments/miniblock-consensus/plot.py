"""Generate the report figure from the portable results (matplotlib)."""
import matplotlib.pyplot as plt
from tables import HERE, load
D = load(HERE / 'results.csv')
fig, axes = plt.subplots(1, 3, figsize=(13, 3.9),layout='constrained')
ks=[1,2,5,10]; colors={'simplex':'#245b89','kudzu':'#b45326'}
for protocol in colors:
    for topology, style in [('local2','-'),('split','--')]:
        rows=[D[protocol,15,topology,1,.25,k,'4096'] for k in ks]
        label=f"{protocol.title()} · {'local' if topology=='local2' else 'split'}"
        for ax,key in zip(axes[:2],['capacity_minis_s','p95_ms']):
            ax.plot(range(len(ks)),[float(r[key]) for r in rows],linestyle=style,marker='o',ms=3.6,color=colors[protocol],label=label)
            ax.set_xticks(range(len(ks)),ks);ax.set_xlabel('Minis per proposal (K)')
axes[0].axhline(100,color='gray',linestyle=':',lw=1.5);axes[0].set_ylabel('Saturated delivery rate (minis/s)');axes[0].set_title('Capacity at 4 KiB/mini',loc='left');axes[0].legend(fontsize=8,frameon=False)
axes[1].set_ylabel('Seal to all replicas, p95 (ms)');axes[1].set_title('Latency at 100 minis/s',loc='left')
axes[1].annotate('Split K=1: queue growing', xy=(0,68.8), xytext=(.30,85),
                 fontsize=8, arrowprops={'arrowstyle':'->','lw':.7,'color':'#49505a'})
for bw,color in [(1,'#337468'),(10,'#84456a')]:
    for topo,style in [('local2','-'),('split','--')]:
        sizes=[4096,32768,131072];r=[D['simplex',15,topo,bw,.25,2,str(s)] for s in sizes];axes[2].plot(range(3),[float(a['capacity_minis_s']) for a in r],style,marker='o',ms=3.6,color=color,label=f"{bw} Gbit/s · {'local' if topo=='local2' else 'split'}")
axes[2].axhline(100,color='gray',linestyle=':',lw=1.5);axes[2].set_xticks(range(3),['4','32','128']);axes[2].set_xlabel('Size per mini (KiB)');axes[2].set_title('Simplex, K=2',loc='left');axes[2].set_ylabel('Saturated delivery rate (minis/s)');axes[2].legend(fontsize=8,frameon=False)
for ax in axes:ax.grid(axis='y',alpha=.18);ax.spines[['right','top']].set_visible(False);ax.set_ylim(bottom=0)
fig.savefig(HERE/'capacity-latency.png',dpi=170)
