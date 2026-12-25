#!/bin/sh
# Regenerate engine/src/gen. schema.json is the reflection dump of Typst 0.15.1 (tools/schema), rust.json what
# rustsrc.py extracts from its sources: TYPST_SRC=<checkout> scripts/gen/run.sh refreshes the latter.
set -e
cd "$(dirname "$0")"
if [ -n "$TYPST_SRC" ]; then python3 -I -c 'import json,sys; sys.path.insert(0,"."); from rustsrc import scan
e,f=scan(sys.argv[1]); json.dump({"elems":e,"funcs":[[list(k),v] for k,v in f.items()]},open("rust.json","w"),indent=0,default=sorted)' "$TYPST_SRC"; fi
exec python3 -I schema.py schema.json rust.json ../../engine/src
