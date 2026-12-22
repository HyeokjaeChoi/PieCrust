"""S4: a person takes 400 s to decide. ui | http with heartbeat | http without. python3 s4_longwait.py"""
import sys; HOLD = 400; src = open('s4_channel.py').read(); exec(src[:src.index("s, b, r = make('chan')")])
def one(name, ch, beat):
    s, b, r = make('wait-' + name)
    if not beat: b.nobeat = True
    v = run(r, program='echo', args=['late'], channel=ch, wait=HOLD + 60); print(name, '|', v[:160], '| boundary log', b.log, flush=True); r.p.kill()
GATE['hold'] = HOLD
T = [threading.Thread(target=one, args=a) for a in (('ui', 'ui', True), ('http-beat', 'http', True), ('http-silent', 'http', False))]
[t.start() for t in T]; [t.join() for t in T]
