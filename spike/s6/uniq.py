import json,sys,glob,hashlib
def sig(p):
    d=json.load(open(p)); return hashlib.sha1(json.dumps(d['states'],sort_keys=True).encode()).hexdigest()
sets=[{sig(f) for f in glob.glob(a+'/*.json')} for a in sys.argv[1:]]
print([len(s) for s in sets], 'common', len(set.intersection(*sets)))
