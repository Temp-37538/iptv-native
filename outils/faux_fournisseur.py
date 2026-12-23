"""Faux fournisseur Xtream pour les essais : affiches dessinées, fiches, guide, vidéo.

python3 outils/faux_fournisseur.py, puis dans l'appli : http://127.0.0.1:8098,
n'importe quel identifiant, n'importe quel mot de passe ("faux" est refusé).
Demande Pillow.
"""
import json, os, re, http.server, socketserver, io, time, base64, hashlib, functools
from urllib.parse import urlparse, parse_qs
from PIL import Image, ImageDraw, ImageFont
R0=os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
V=f'{R0}/spikes/media/test.mp4'; H='http://127.0.0.1:8098'
F=f'{R0}/crates/iptv-app/assets/fonts/InstrumentSerif_400Regular_Italic.ttf'
A="Le Dernier|La Grande|Un Autre|Les Enfants de la|Sous la|Une Nuit de|Retour vers la|Au bout de la|L'Étoile de la|Les Ombres de la".split('|')
B="Lumière|Forêt|Tempête|Rivière|Montagne|Frontière|Promesse|Mémoire|Marée|Citadelle|Brume|Vallée".split('|')
def nm(i): return f"{A[i%10]} {B[(i//10+i)%12]}"+("" if i<120 else f" {i//120+1}")
G=["Action","Aventure","Comédie","Drame","Documentaires","Famille","Fantastique","Horreur","Policier","Romance","Science-fiction","Thriller"]
now=int(time.time())
def cats(p,n): return [{"category_id":str(i+1),"category_name":f"{p}{g}"} for i,g in enumerate(n)]
LC=["FR | Généralistes","FR | Cinéma","FR | Sport","FR | Info","FR | Jeunesse","FR | Documentaires","BE | Belgique","CH | Suisse","XXX | Adultes"]
CH="Chaîne Une|Canal Horizon|Info Matin|Sport Direct|Ciné Classique|Planète Nature|Jeunesse Plus|Musique 24|Régions|Culture Soir".split('|')
L={
 'get_live_categories':cats("",LC),'get_vod_categories':cats("Films | ",G),'get_series_categories':cats("Séries | ",G),
 'get_live_streams':[{"num":i,"stream_id":i,"name":CH[i%10]+(" HD" if i%3 else " 4K"),"stream_icon":f"{H}/logo/{i}.png" if i%7 else "","category_id":str(i%9+1),"tv_archive":int(i%2),"tv_archive_duration":7*(i%2)} for i in range(1,901)],
 'get_vod_streams':[{"num":i,"stream_id":i,"name":nm(i),"stream_icon":f"{H}/poster/{i}.jpg" if i%23 else f"{H}/absent.jpg","rating":str(5+(i*7%45)/10),"added":str(1700000000+i*3600),"category_id":str(i%12+1),"container_extension":"mp4"} for i in range(1,9001)],
 'get_series':[{"num":i,"series_id":i,"name":nm(i*7+3),"cover":f"{H}/poster/{i+50000}.jpg","rating":str(6+(i*3%35)/10),"category_id":str(i%12+1),"last_modified":str(1700000000+i*3600)} for i in range(1,2501)],
}
PLOT="Quand une archiviste découvre une carte oubliée dans les caves de la ville, elle entraîne son frère dans un voyage que personne n'est censé refaire. Au fil des étapes, leurs souvenirs cessent de concorder."
def info(q):
    a=q.get('action',[None])[0]
    if a is None: return {"user_info":{"auth":1,"status":"Active","exp_date":"1893456000","active_cons":0,"max_connections":2,"allowed_output_formats":["ts","m3u8"]}}
    if a=='get_vod_info':
        i=int(q['vod_id'][0]); return {"info":{"name":nm(i),"plot":PLOT,"genre":"Drame, Aventure","director":"Claire Montel","cast":"Hugo Vasseur, Inès Laroche, Marc Delon, Sofia Brandt","releasedate":"2024-03-14","rating":7.4,"duration_secs":6720,"movie_image":f"{H}/poster/{i}.jpg","backdrop_path":[]},"movie_data":{"stream_id":i,"name":nm(i),"container_extension":"mp4"}}
    if a=='get_series_info':
        i=int(q['series_id'][0]); return {"info":{"name":nm(i*7+3),"plot":PLOT,"genre":"Policier, Drame","cast":"Hugo Vasseur, Inès Laroche","releaseDate":"2021-09-02","rating":"8.1","cover":f"{H}/poster/{i+50000}.jpg"},"seasons":[],"episodes":{str(s):[{"id":str(i*1000+s*100+e),"episode_num":e,"season":s,"title":["Les cendres","La clé de cuivre","Un train pour rien","Ce que dit la pluie","Le témoin","Retour"][e-1],"container_extension":"mp4","info":{"duration_secs":2880+e*60,"plot":PLOT[:150],"movie_image":f"{H}/still/{i*1000+s*100+e}.jpg"}} for e in range(1,7)] for s in (1,2,3)}}
    if a=='get_short_epg':
        b=lambda t:base64.b64encode(t.encode()).decode(); s=now-now%1800-1800
        T=["Le journal","Enquête en région","La météo","Grand format : les marées","Débat du soir","Cinéma : La Grande Brume"]
        return {"epg_listings":[{"title":b(T[k%6]),"description":b(PLOT[:180]),"start_timestamp":str(s+k*2700),"stop_timestamp":str(s+(k+1)*2700)} for k in range(8)]}
    return L.get(a,[])
@functools.lru_cache(400)
def art(kind,i):
    h=hashlib.md5(str(i).encode()).digest(); c1=(20+h[0]//2,18+h[1]//3,30+h[2]//2); c2=(90+h[3]//2,50+h[4]//2,40+h[5]//2)
    w,hh={'poster':(300,450),'still':(256,144),'logo':(160,80)}[kind]
    im=Image.new('RGB',(1,64)); [im.putpixel((0,y),tuple(int(a+(b-a)*y/63) for a,b in zip(c1,c2))) for y in range(64)]
    im=im.resize((w,hh)); d=ImageDraw.Draw(im)
    x,y,r=h[6]*w//255,h[7]*hh//510,30+h[8]//3; d.ellipse((x-r,y-r,x+r,y+r),fill=tuple(min(255,v+50) for v in c2))
    d.polygon([(0,hh),(w*h[9]//255,hh*2//3),(w,hh)],fill=c1)
    if kind=='poster':
        f=ImageFont.truetype(F,44); t=nm(i if i<50000 else (i-50000)*7+3); yy=hh-150
        for line in (lambda ws:[' '.join(ws[:-1]),ws[-1]])(t.split()): d.text((22,yy),line,font=f,fill=(248,236,224)); yy+=46
    if kind=='logo': d.text((14,18),CH[i%10].split()[0],font=ImageFont.truetype(F,38),fill=(255,255,255))
    o=io.BytesIO(); im.save(o,'PNG' if kind=='logo' else 'JPEG'); return o.getvalue()
class R(http.server.BaseHTTPRequestHandler):
    protocol_version='HTTP/1.1'
    def log_message(self,*a): pass
    def out(self,b,t='application/json',code=200):
        self.send_response(code); self.send_header('content-type',t); self.send_header('content-length',str(len(b))); self.end_headers()
        try: self.wfile.write(b)
        except OSError: pass
    def do_GET(self):
        u=urlparse(self.path)
        if u.path=='/player_api.php':
            q=parse_qs(u.query)
            if q.get('password')==['faux']: return self.out(b'{"user_info":{"auth":0}}')
            return self.out(json.dumps(info(q)).encode())
        m=re.match(r'/(poster|still|logo)/(\d+)',u.path)
        if m: return self.out(art(m[1],int(m[2])),'image/jpeg')
        if u.path=='/absent.jpg': return self.out(b'',code=404)
        n=os.path.getsize(V); m=re.match(r'bytes=(\d+)-(\d*)',self.headers.get('range') or ''); a=int(m[1]) if m else 0; e=int(m[2]) if m and m[2] else n-1
        print('VIDEO',u.path,a,flush=True); self.send_response(206 if m else 200); self.send_header('accept-ranges','bytes')
        if m: self.send_header('content-range',f'bytes {a}-{e}/{n}')
        self.send_header('content-length',str(e-a+1)); self.end_headers()
        with open(V,'rb') as f:
            f.seek(a)
            try: self.wfile.write(f.read(e-a+1))
            except OSError: pass
class S(socketserver.ThreadingMixIn,http.server.HTTPServer): daemon_threads=True
S(('127.0.0.1',8098),R).serve_forever()
