"""Bundle the review as a single offline file using only the standard library."""
from pathlib import Path
from base64 import b64encode
from hashlib import sha256

root = Path(__file__).resolve().parent
data = b64encode((root/'sky.svg').read_bytes()).decode()
css = (root/'desk.css').read_text().replace('sky.svg','data:image/svg+xml;base64,'+data)
font = b64encode((root/'assets/ibm-plex-sans.ttf').read_bytes()).decode()
css = css.replace('assets/ibm-plex-sans.ttf','data:font/ttf;base64,'+font)
js = (root/'desk.js').read_text()
doc = (root/'index.html').read_text()
doc = doc.replace('</head>','<!-- IBM Plex Sans\n'+(root/'assets/OFL.txt').read_text()+'-->\n</head>')
digest = b64encode(sha256(js.encode('utf-8')).digest()).decode()
doc = doc.replace("script-src 'self'", "script-src 'sha256-" + digest + "'")
doc = doc.replace('<link rel="stylesheet" href="desk.css">','<style>'+css+'</style>')
doc = doc.replace('<script defer src="desk.js"></script>','')
doc = doc.replace('</body>', '<script>'+js+'</script></body>')
(root/'Workbench.html').write_text(doc)
