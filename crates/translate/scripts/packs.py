"""Writes the list of language packs from Mozilla's registry of models.

    python3 -I crates/translate/scripts/packs.py > crates/translate/packs.tsv

Downloads every file once, about 1 GB, to measure it and to take its hash: nothing
else says what they must contain. Each line is

    language  direction  role  path  size  sha256  unpacked size

where the direction is seen from English, and size and hash are those of the file as
downloaded, compressed with gzip.
"""

import hashlib
import json
import sys
import urllib.request
import zlib

BASE = "https://storage.googleapis.com/moz-fx-translations-data--303e-prod-translations-data"
LANGUAGES = "ar cs da de el es fi fr hu it ja ko nl pl pt ro ru sv tr uk zh".split()
ROLES = {"model": ["model"], "vocab": ["source", "target"], "srcVocab": ["source"], "trgVocab": ["target"]}


def get(path):
    with urllib.request.urlopen(f"{BASE}/{path}") as response:
        return response.read()


def chosen(models):
    """The released model, and the lighter one when there are two."""
    released = [m for m in models if (m["releaseStatus"] or "").startswith("Release")]
    return min(released, key=lambda m: m["files"]["model"]["uncompressedSize"])


registry = json.loads(get("db/models.json"))["models"]
for language in LANGUAGES:
    for direction, pair in (("from", f"{language}-en"), ("to", f"en-{language}")):
        files = chosen(registry[pair])["files"]
        for name, roles in ROLES.items():
            if name not in files:
                continue
            path = files[name]["path"]
            packed = get(path)
            plain = zlib.decompress(packed, wbits=31)
            expected = files[name].get("uncompressedHash")
            if expected and hashlib.sha256(plain).hexdigest() != expected:
                sys.exit(f"{path} is not what the registry says")
            digest = hashlib.sha256(packed).hexdigest()
            for role in roles:
                print(language, direction, role, path, len(packed), digest, len(plain), sep="\t", flush=True)
