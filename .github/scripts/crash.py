"""Prints the threads of a crash report of macOS, the one that crashed first."""

import json
import sys

with open(sys.argv[1], encoding="utf-8") as report:
    report.readline()
    crash = json.load(report)
print(crash["procName"], crash["exception"], crash.get("termination"))
images = crash["usedImages"]
threads = sorted(enumerate(crash["threads"]), key=lambda t: not t[1].get("triggered"))
for number, thread in threads:
    print(f"\n{number} {thread.get('name', '')} {'CRASHED' if thread.get('triggered') else ''}")
    for frame in thread["frames"][:60 if thread.get("triggered") else 12]:
        image = images[frame["imageIndex"]].get("name", "?")
        print(f"  {image:24} {frame.get('symbol', hex(frame['imageOffset']))} {frame.get('sourceFile', '')}:{frame.get('sourceLine', '')}")
