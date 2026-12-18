"""Build Workbench.html with the local scripts, styles, fonts and artwork."""
from base64 import b64encode
from hashlib import sha256
from pathlib import Path
import re

root = Path(__file__).resolve().parent
doc = (root / "index.html").read_text()
css_files = re.findall(r'<link rel="stylesheet" href="([\w.-]+)">', doc)
js_files = re.findall(r'<script defer src="([\w.-]+)"></script>', doc)
styles = "\n".join((root / path).read_text() for path in css_files)
scripts = "\n;\n".join((root / path).read_text() for path in js_files)

for path, mime in [("assets/ibm-plex-sans.ttf", "font/ttf"), ("assets/harbor.svg", "image/svg+xml")]:
    content = b64encode((root / path).read_bytes()).decode()
    styles = styles.replace(path, f"data:{mime};base64,{content}")

digest = b64encode(sha256(scripts.encode()).digest()).decode()
license_text = (root / "assets/OFL.txt").read_text()
doc = doc.replace("script-src 'self'", f"script-src 'sha256-{digest}'")
doc = re.sub(r'<link rel="stylesheet" href="[\w.-]+">\s*', "", doc)
doc = re.sub(r'<script defer src="[\w.-]+"></script>\s*', "", doc)
doc = doc.replace("</head>", f"<style>{styles}</style>\n<!-- IBM Plex Sans\n{license_text}-->\n</head>")
doc = doc.replace("</body>", f"<script>{scripts}</script></body>")
(root / "Workbench.html").write_text(doc)

