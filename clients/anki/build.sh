#!/bin/sh
# Packages the add-on. Prints the path of the .ankiaddon file.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$here/build"
rm -f "$here/build/clockblock.ankiaddon"
cd "$here/clockblock"
# Anki wants the files at the top, and no __pycache__.
zip -q -X "$here/build/clockblock.ankiaddon" __init__.py link.py manifest.json
echo "$here/build/clockblock.ankiaddon"
