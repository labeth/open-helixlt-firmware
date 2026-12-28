#!/usr/bin/env python3
# ENGMODEL-OWNER-UNIT: FU-FW-DSP-ENGINE
"""Print an ITF trace (quint run/verify --out-itf) of the OHL spec compactly, one line per state."""
import json
import sys

ITF = {
    '#bigint': int,
    '#set': lambda x: sorted([v(e) for e in x], key=str),
    '#map': lambda x: {str(v(k)): v(val) for k, val in x},
    '#tup': lambda x: tuple(v(e) for e in x),
}


def v_dict(x):
    tag = next((k for k in ITF if k in x), None)
    if tag:
        return ITF[tag](x[tag])
    return {k: v(val) for k, val in x.items()}


def v(x):
    if isinstance(x, dict):
        return v_dict(x)
    if isinstance(x, list): return [v(e) for e in x]
    return x

KIND = {0: 'D', 1: 'F', 2: 'R', -1: '-'}
def fr(f):
    return f"{KIND[f['kind']]}e{f['epoch']}s{f['seq']}a{f['ack']}w{f['win']}c{f['count']}m{f['msg']}"
def ep(e):
    return (f"e{e['epoch']}{'P' if e['pending'] else ''} nx{e['nextSeq']} ak{e['acked']} rx{e['rxSeq']} "
            f"lc{e['lastCount']} pw{e['peerWin']} st{e['stall']} out{e['outQ']} in{e['inQ']}")
def tx(t):
    return '[' + ' '.join(('>' if i == t['dma'] else '') + fr(f) for i, f in enumerate(t['ring'])) + f"] done{t['done']}"

t = json.load(open(sys.argv[1]))
for i, s in enumerate(t['states']):
    s = {k.split("::")[-1]: v(val) for k, val in s.items()}
    act = s.get('actionTaken', '')
    print(f"{i:3} {act:12} H: {ep(s['host'])} {tx(s['htx'])}")
    print(f"    {'':12} D: {ep(s['dsp'])} {tx(s['dtx'])} mode{s['dspMode']} up{int(s['up'])} wd{s['wd']} "
          f"boot{int(s['needsBoot'])} hDel{s['hDelivered']} dDel{s['dDelivered']} adopts h{s['hostAdopts']} d{s['dspAdopts']} rst{s['hostRestarts']}")
