"""Update just the Tidy Folder demo in an Affiche or portfolio checkout."""
from pathlib import Path
import hashlib
import re
import shutil
import sys

repo, media = map(Path, sys.argv[1:])
gif = media / 'tidy-folder.gif'
key = hashlib.sha256(gif.read_bytes()).hexdigest()[:12]
portfolio = repo / 'data/projectsData.ts'
if portfolio.exists():
    text = portfolio.read_text()
    pattern = r"/media/affiche-native/tidy-folder(?:-[a-z0-9]+)?'"
    assert len(re.findall(pattern, text)) == 1
    old = re.search(pattern, text).group()[:-1]
    new = f'/media/affiche-native/tidy-folder-{key}'
    text = text.replace(old + "'", new + "'")
    text, n = re.subn(r"affiche-native/tour.mp4[^']*'", f"affiche-native/tour.mp4?v={key}'", text)
    assert n == 1
    public = repo / 'public'
    for ext in ['gif', 'webp']:
        source = media / f'tidy-folder.{ext}'
        target = public / (new[1:] + '.' + ext)
        shutil.copyfile(source, target)
        if old != new:
            (public / (old[1:] + '.' + ext)).unlink(missing_ok=True)
        shutil.copyfile(source, public / f'media/affiche-geist/folder-pop.{ext}')
    shutil.copyfile(gif, public / 'media/affiche-folder-pop.gif')
    for destination in ['affiche.mp4', 'affiche-native/tour.mp4']:
        shutil.copyfile(media / 'tour.mp4', public / 'media' / destination)
    portfolio.write_text(text)
else:
    readme = repo / 'README.md'
    text, n = re.subn(r'docs/media/tidy-folder\.gif(?:\?v=[\w-]+)?', f'docs/media/tidy-folder.gif?v={key}', readme.read_text())
    assert n == 1
    shutil.copyfile(gif, repo / 'docs/media/tidy-folder.gif')
    readme.write_text(text)
