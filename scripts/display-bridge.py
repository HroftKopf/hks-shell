"""Niri display query and independent preview watchdog. No shell invocation."""
import json
import select
import subprocess
import sys
import time

def command(*args):
    p = subprocess.run(["niri", "msg", *args], text=True, capture_output=True, timeout=4)
    if p.returncode:
        raise RuntimeError(p.stderr.strip() or "Niri rejected the command")
    return p.stdout

def outputs():
    data = json.loads(command("--json", "outputs"))
    if not isinstance(data, dict):
        raise ValueError("Unexpected Niri output response")
    return data

def mode_string(m):
    return f'{m["width"]}x{m["height"]}@{m["refresh_rate"]/1000:.3f}'

def current(o):
    i = o.get("current_mode")
    modes = o.get("modes", [])
    return mode_string(modes[i]) if isinstance(i,int) and 0 <= i < len(modes) else ""

def transform(o):
    t = str(o["logical"]["transform"]).lower()
    t = t.removeprefix("_").replace("_", "-")
    return {"flipped90":"flipped-90","flipped180":"flipped-180","flipped270":"flipped-270"}.get(t,t)

def value(o, field):
    if field == "mode":
        return current(o)
    if field == "scale":
        return str(o["logical"]["scale"])
    if field == "transform":
        return transform(o)
    raise ValueError("Unsupported field")

def snapshot(data):
    for name,o in sorted(data.items()):
        logical = o.get("logical")
        if not logical or not current(o):
            continue
        def enc(v):
            return str(v).encode().hex()
        fields = [name, o.get("make",""), o.get("model",""), current(o),
                  logical["scale"], transform(o), logical["x"], logical["y"],
                  logical["width"], logical["height"],
                  int(bool(o.get("vrr_supported"))),int(bool(o.get("vrr_enabled"))),
                  ",".join(mode_string(m) for m in o.get("modes",[]))]
        print("O\t"+"\t".join(map(enc,fields)),flush=True)

def validate(o,field,requested):
    if not o.get("logical") or not current(o):
        raise ValueError("Display is not active")
    if field == "mode":
        if o.get("is_custom_mode"):
            raise ValueError("Custom modes cannot be safely restored")
        if requested not in [mode_string(m) for m in o.get("modes",[])]:
            raise ValueError("Unsupported display mode")
    elif field == "scale":
        if not 0.75 <= float(requested) <= 3:
            raise ValueError("Scale outside supported range")
    elif field == "transform":
        if requested not in ("normal","90","180","270","flipped","flipped-90","flipped-180","flipped-270"):
            raise ValueError("Unsupported rotation")
    else:
        raise ValueError("Unsupported display setting")

def matches(o,field,requested):
    actual=value(o,field)
    return abs(float(actual)-float(requested)) < .01 if field=="scale" else actual==requested

def preview(name,field,requested):
    before=outputs().get(name)
    if before is None:
        raise ValueError("Display disconnected")
    validate(before,field,requested)
    old=value(before,field)
    keep=False
    try:
        # The watchdog owns rollback, even if the Rust UI crashes or closes.
        command("output",name,field,requested)
        now=outputs().get(name)
        if not now or not matches(now,field,requested):
            raise RuntimeError("Display did not accept requested value")
        print("READY",flush=True)
        readable,_,_=select.select([sys.stdin],[],[],15)
        if readable and sys.stdin.readline().strip()=="keep":
            keep=True
    finally:
        if not keep:
            command("output",name,field,old)
            restored=outputs().get(name)
            if not restored or not matches(restored,field,old):
                raise RuntimeError("Could not verify display rollback")
    print("KEPT" if keep else "REVERTED",flush=True)

def main():
    if sys.argv[1:] == ["list"]:
        snapshot(outputs())
    elif len(sys.argv)==5 and sys.argv[1]=="preview":
        preview(*sys.argv[2:])
    else:
        raise ValueError("Invalid display command")

if __name__=="__main__":
    try:
        main()
    except Exception as exc:
        print("ERROR\t"+str(exc).replace("\n"," ").replace("\t"," ")[:300],flush=True)
        sys.exit(1)
