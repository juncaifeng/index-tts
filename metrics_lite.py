"""Minimal Prometheus text-format metrics (no external dependency)."""
import threading

_lock = threading.Lock()
_counters = {}
_gauges = {}
_hist = {}
_help = {}

def _key(name, labels):
    return (name, tuple(sorted((labels or {}).items())))

def _labels_str(labels):
    if not labels:
        return ""
    return "{" + ",".join(f'{k}="{v}"' for k, v in sorted(labels.items())) + "}"

def inc(name, labels=None, value=1.0, help_text=""):
    k = _key(name, labels)
    with _lock:
        _counters[k] = _counters.get(k, 0.0) + value
    _help.setdefault(name, ("counter", help_text))

def observe(name, value, labels=None, help_text=""):
    k = _key(name, labels)
    with _lock:
        s, c = _hist.get(k, (0.0, 0))
        _hist[k] = (s + float(value), c + 1)
    _help.setdefault(name, ("summary", help_text))

def gauge(name, value, labels=None, help_text=""):
    k = _key(name, labels)
    with _lock:
        _gauges[k] = float(value)
    _help.setdefault(name, ("gauge", help_text))

def render():
    lines = []
    with _lock:
        for name, (typ, h) in _help.items():
            lines.append(f"# HELP {name} {h}")
            lines.append(f"# TYPE {name} {typ}")
            if typ == "counter":
                for (n, labels), v in _counters.items():
                    if n == name:
                        lines.append(f"{name}{_labels_str(dict(labels))} {v}")
            elif typ == "gauge":
                for (n, labels), v in _gauges.items():
                    if n == name:
                        lines.append(f"{name}{_labels_str(dict(labels))} {v}")
            else:
                for (n, labels), (s, c) in _hist.items():
                    if n != name:
                        continue
                    ls = _labels_str(dict(labels))
                    lines.append(f"{name}_sum{ls} {s}")
                    lines.append(f"{name}_count{ls} {c}")
    return "\n".join(lines) + "\n"
