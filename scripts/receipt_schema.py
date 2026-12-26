"""Result checks shared by Windows, Linux and opt-in metadata probes."""
import os


def catalog(commands):
    specs = {}
    for spec in commands:
        name = spec["command"]
        assert name not in specs, name
        specs[name] = spec
        result = spec["result"]
        if result["data_type"] == "object":
            assert result.get("fields") or result.get("one_of_fields"), name
        else:
            assert result["data_type"] == "array" and (result.get("item_fields") or result.get("one_of_item_fields")), name
        fields = [f["name"] for f in spec["arguments"]]
        assert len(fields) == len(set(fields)), (name, fields)
        assert spec["available"] == (os.name == "nt" or spec["linux_headless"]), name
    assert len(specs) >= 106
    return specs


def validate(spec, reply, checked):
    name = spec["command"]
    data = reply.get("data")
    if data is None:
        assert not reply.get("ok"), (name, "missing result")
        return
    assert reply["command"] == spec["operation"], (name, reply["command"])
    result = spec["result"]
    if result["data_type"] == "object":
        assert isinstance(data, dict), name
        alternative = any(all(data.get(k) == v for k, v in alt.items()) for alt in result.get("alternatives", ()))
        if not alternative or "summary" in data:
            missing = set(result.get("fields", [])) - data.keys()
            assert not missing, (name, missing, list(data))
            if "one_of_fields" in result:
                assert any(set(keys) <= data.keys() for keys in result["one_of_fields"]), (name, list(data))
            if reply.get("mode") == "desktop":
                assert not set(result.get("desktop_fields", [])) - data.keys(), name
            if "summary_fields" in result:
                summary = data["summary"]
                assert not set(result["summary_fields"]) - summary.keys(), (name, summary)
                assert summary["succeeded"] == summary["written"], (name, summary)
                assert summary["total"] == sum(summary[k] for k in result["summary_fields"]
                                               if k not in ("total", "succeeded")), (name, summary)
    else:
        assert isinstance(data, list), name
        for row in data:
            if result.get("one_of_item_fields"):
                assert any(set(keys) <= row.keys() for keys in result["one_of_item_fields"]), (name, list(row))
            elif not row.get("error"):
                assert not set(result["item_fields"]) - row.keys(), (name, list(row))
    checked.add(name)


def report(checked):
    print("Validated receipts:", " | ".join(sorted(checked)), flush=True)
