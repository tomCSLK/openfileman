# Kleiner Ersatz für die Laufzeit der Leinwand: setzt Werte, Schleifen, Bedingungen und Einbindungen ein
import sys,re,json,os,subprocess,html
D,name,w,h,out=sys.argv[1:6]
names=[f[:-8] for f in os.listdir(D) if f.endswith('.dc.html')]
def teil(n):
    s=open(f'{D}/{n}.dc.html').read()
    return {'t':re.search(r'</helmet>(.*?)</x-dc>',s,re.S).group(1),'j':re.search(r'data-dc-script[^\n]*>\n(.*?)</script>',s,re.S).group(1)}
# Der Entwurf selbst und alles, was er einbindet
P={};offen=[name]
while offen:
    n=offen.pop()
    if n in P or n not in names: continue
    P[n]=teil(n);offen+=re.findall(r'<dc-import name="([^"]+)"',P[n]['t'])
js='''
class DCLogic{constructor(p){this.props=p;this.state={}}setState(){}}
const P=%s;const fehlt=[];
const get=(v,p)=>{p=p.trim();if(p==='true')return true;if(p==='false')return false;let r=p.split('.').reduce((a,k)=>a==null?a:a[k],v);if(r===undefined)fehlt.push(p);return r};
const fill=(s,v)=>{const m=s.match(/^\\{\\{([^}]*)\\}\\}$/);return m?get(v,m[1]):s.replace(/\\{\\{([^}]*)\\}\\}/g,(_,p)=>get(v,p))};
function walk(src,dst,v){for(const n of [...src.childNodes]){
 if(n.nodeType===3){dst.append(String(fill(n.data,v)));continue}
 if(n.nodeType!==1)continue;const t=n.localName;
 if(t==='sc-if'){if(fill(n.getAttribute('value'),v))walk(n,dst,v);continue}
 if(t==='sc-for'){for(const it of fill(n.getAttribute('list'),v))walk(n,dst,{...v,[n.getAttribute('as')]:it});continue}
 if(t==='dc-import'){const p={};for(const a of n.attributes)p[a.name]=fill(a.value,v);mount(p.name,p,dst);continue}
 const e=n.cloneNode(false);for(const a of [...n.attributes]){const r=fill(a.value,v);if(typeof r==='function')e.removeAttribute(a.name);else e.setAttribute(a.name,r)}
 dst.append(e);walk(n,e,v)}}
function mount(name,props,dst){const C=eval('('+P[name].j.trim()+')');const v=new C(props).renderVals();const d=new DOMParser().parseFromString('<body>'+P[name].t+'</body>','text/html');walk(d.body,dst,v)}
mount(%s,{},document.body);document.title='fehlt:'+fehlt.join(',');
const zu=[];for(const e of document.querySelectorAll('span,button,div,section,footer'))if(e.scrollWidth>e.clientWidth+1&&e.clientWidth)zu.push(e.textContent.slice(0,60).trim()+' '+e.scrollWidth+'>'+e.clientWidth);
const b=[...document.querySelectorAll('section')].map(s=>Math.round(s.getBoundingClientRect().height));
const pre=document.createElement('script');pre.type='x';pre.id='bericht';pre.textContent='BERICHT '+JSON.stringify({fehlt,zu,b,h:document.body.scrollHeight});document.body.append(pre);
'''%(json.dumps(P).replace('</','<\\/'),json.dumps(name))
f=out[:-4]+'.html'
open(f,'w').write('<!doctype html><meta charset=utf-8><style>body{margin:0}</style><body><script>'+js+'</script>')
b=['google-chrome','--headless=new','--disable-gpu','--no-first-run',f'--user-data-dir={os.path.dirname(out)}/chrome',f'--window-size={w},{h}']
subprocess.run(b+[f'--screenshot={out}','--hide-scrollbars','file://'+f],stderr=subprocess.DEVNULL)
d=subprocess.run(b+['--dump-dom','file://'+f],capture_output=True,text=True).stdout
print(re.findall(r'BERICHT (.*?)</script>',d)[-1:] or d[-500:])
