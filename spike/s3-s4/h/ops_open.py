"""Which of the known Seatbelt operations does the running pi hold without any filter?"""
import sys; sys.argv = ['x']; exec(open('../out/ops.py').read().split('B=')[0].rsplit('def left',1)[0])
from common import *; port, P = stack(); s = Session(fresh('ops'), port); r = s.pi(); r.call(type='get_state')
print('open:', [o for o in base if chk(r.p.pid, o) == 0]); r.close()
