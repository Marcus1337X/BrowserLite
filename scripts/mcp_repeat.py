"""Repeat the real stdio suite with fresh per-round profiles on Windows Actions."""
from collections import Counter
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

if os.environ.get("GITHUB_ACTIONS") != "true":
    raise SystemExit("Hosted runners only")

results = Path("rounds")
if sys.argv[1] == "summary":
    rows = [json.loads(p.read_text(encoding="utf8")) for p in results.glob("*.json")]
    tools = set().union(*(r.get("tools", []) for r in rows))
    passed = Counter(tool for r in rows for tool in set(r.get("passed", [])))
    clean = sum(r["ok"] for r in rows)
    print("Completed",len(rows),"clean",clean,"catalog",len(tools))
    for tool in sorted(tools):
        print(tool, passed[tool], "/100 successful invocation rounds", clean, "/100 fully verified rounds")
    for row in rows:
        if not row["ok"]:
            print("Failed round",row["round"],row.get("failures"),sorted(tools-set(row.get("passed",[]))))
    if len({r["round"] for r in rows}) != 100 or len(rows)!=100 or len(tools)!=98 or clean<100:
        raise SystemExit("Investigate every incomplete or failed round")
    raise SystemExit(0)

results.mkdir()
source = Path("dist/lab").resolve()
shard = int(sys.argv[1])
failed = []
for n in range((shard-1)*5+1,shard*5+1):
    report = (results/f"round-{n}.json").resolve()
    # Hard links keep the package immutable and avoid duplicating the embedded core.
    with tempfile.TemporaryDirectory(dir=source.parent,ignore_cleanup_errors=True) as tmp:
        target = Path(tmp)/"BrowserLite.exe"
        os.link(source/target.name,target)
        for lib in ("react","react-dom"):
            relative = Path("node_modules")/lib/"umd"/(lib+".production.min.js")
            (target.parent/relative).parent.mkdir(parents=True)
            shutil.copyfile(source/relative,target.parent/relative)
        print("BEGIN",n,flush=True)
        try:
            proc = subprocess.run([sys.executable,"-u","scripts/mcp-desktop.py",str(target)],
                env=dict(os.environ,ALL_TOOLS="true",NETWORK_ONLY="false",MCP_ROUND_FILE=str(report)),
                timeout=180)
            ok = proc.returncode==0
        except subprocess.TimeoutExpired:
            ok = False
        row = json.loads(report.read_text(encoding="utf8")) if report.exists() else {}
        ok = ok and len(row.get("tools",[]))==98 and row["tools"]==row["passed"] and len(row["actions"])==29
        row.update(round=n,ok=ok)
        report.write_text(json.dumps(row),encoding="utf8")
        print("ROUND",n,ok,flush=True)
        if not ok:
            failed.append(n)
if failed:
    raise SystemExit(f"Failed rounds {failed}")
