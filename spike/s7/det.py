import os, sys, time
mode = sys.argv[1]
if os.fork() == 0:
    if mode == 'setsid': os.setsid()
    else: os.setpgid(0, 0)
    if os.fork(): os._exit(0)      # double fork: parent becomes launchd
    time.sleep(61); os._exit(0)
time.sleep(1); print('parent done')
