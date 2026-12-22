import json,sys
d=json.load(open(sys.argv[1])); print(d['vars'])
for s in d['states']: print(s.get('mbt::actionTaken'), json.dumps({k:v['value'] for k,v in s.get('mbt::nondetPicks',{}).items() if v['tag']=='Some'}))
