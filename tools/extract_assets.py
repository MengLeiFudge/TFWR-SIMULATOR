import hashlib
import json
import os
import re
from pathlib import Path

DATA_FOLDER = "TheFarmerWasReplaced_Data"
GAME_FOLDER = "The Farmer Was Replaced"
ASSET_FILES = ("resources.assets", "sharedassets0.assets", "globalgamemanagers.assets", "level0")
CODE_FILES = ("Managed/Core.dll", "Managed/Utils.dll")
SUPPORTED_CODE = {
    (
        "da7373f9a634a9a31aa069a1df0f85d970051de1c3df2d849e60bb2448c9f924",
        "ff1a4622a364286a3a7e5e81a52768bc5eeb3a24f05dfe7ded7b1a7f7420e766",
    ),
    (
        "f0efda7c138de8028b1769c121a4b5c17b6bb538aeae5a67d1881e7c4ebd7d25",
        "1939c19ce4bca3ffa570a2db0f80f3117e6eba7a2a8f706c8aec2d0ed0edaf1d",
    ),
}


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def find_game_root(explicit):
    if explicit is not None or os.environ.get("TFWR_GAME_ROOT"):
        path = Path(explicit or os.environ["TFWR_GAME_ROOT"]).expanduser()
        root = path.parent if path.name == DATA_FOLDER else path
        if (root / DATA_FOLDER).is_dir():
            return root.resolve()
        raise ValueError(f"No {DATA_FOLDER} found in {root}")

    steam_roots = [
        Path(os.environ.get("ProgramFiles(x86)", "C:/Program Files (x86)")) / "Steam",
        Path.home() / ".local/share/Steam",
        Path.home() / ".var/app/com.valvesoftware.Steam/.local/share/Steam",
    ]
    for steam in steam_roots:
        libraries = [steam]
        manifest = steam / "steamapps/libraryfolders.vdf"
        if manifest.is_file():
            paths = re.findall(r'"path"\s+"([^"]+)"', manifest.read_text(encoding="utf-8-sig"))
            libraries.extend(Path(path.replace("\\\\", "\\")) for path in paths)
        for library in libraries:
            root = library / "steamapps/common" / GAME_FOLDER
            if (root / DATA_FOLDER).is_dir():
                return root.resolve()
    raise ValueError("Game installation not found. Pass --game-root with its Steam installation folder.")


def pointer_refs(value, asset):
    if isinstance(value, list):
        return [pointer_refs(item, asset) for item in value]
    if not isinstance(value, dict):
        return value
    if set(value) == {"m_FileID", "m_PathID"}:
        path_id = value["m_PathID"]
        if not path_id:
            return None
        file_id = value["m_FileID"]
        source = asset.name if not file_id else asset.externals[file_id - 1].path.rsplit("/", 1)[-1]
        return {"$ref": f"{source}:{path_id}"}
    return {key: pointer_refs(item, asset) for key, item in value.items()}


def read_catalogue(root):
    data_dir = root / DATA_FOLDER
    code_fingerprints = tuple(sha256((data_dir / name).read_bytes()) for name in CODE_FILES)
    if code_fingerprints not in SUPPORTED_CODE:
        raise ValueError("Unsupported Core.dll and Utils.dll pair. See the supported Steam builds in README.md.")

    try:
        import UnityPy
        from UnityPy.helpers.TypeTreeGenerator import TypeTreeGenerator
        from UnityPy.helpers.TypeTreeNode import TypeTreeNode
    except ImportError as error:
        raise ValueError("Use Python 3.12 and install the extractor dependencies with pip install -r requirements.txt.") from error

    environment = UnityPy.Environment()
    hashes = {}
    for name in ASSET_FILES:
        content = (data_dir / name).read_bytes()
        hashes[name] = sha256(content)
        environment.load_file(content, name=name)
    hashes.update(zip(CODE_FILES, code_fingerprints))
    unity_version = environment.objects[0].assets_file.unity_version
    generator = TypeTreeGenerator(unity_version)
    generator.load_local_game(str(root))
    if tuple(sha256((data_dir / name).read_bytes()) for name in CODE_FILES) != code_fingerprints:
        raise ValueError("The installed game files changed during extraction. Run extract again.")

    layouts = {}
    objects = []
    for obj in environment.objects:
        if obj.type.name != "MonoBehaviour":
            continue
        script = obj.parse_monobehaviour_head().m_Script.deref().read()
        if script.m_AssemblyName not in {"Core", "Utils"}:
            continue
        kind = ".".join(filter(None, (script.m_Namespace, script.m_ClassName)))
        if obj.assets_file.name != "resources.assets" and kind != "DesignConstants":
            continue
        if kind not in layouts:
            nodes = json.loads(generator.get_nodes_as_json(script.m_AssemblyName + ".dll", kind))
            for index, node in enumerate(nodes):
                if node["m_Name"] == "m_Enabled":
                    node["m_MetaFlag"] = 16384
                if (
                    node["m_Type"] == "string"
                    and index + 3 < len(nodes)
                    and nodes[index + 1]["m_Type"] == "Array"
                    and nodes[index + 3]["m_Type"] != "char"
                ):
                    node["m_Type"] = "vector"
            layouts[kind] = TypeTreeNode.from_list([
                TypeTreeNode(node["m_Level"], node["m_Type"], node["m_Name"], 0, 0,
                             m_MetaFlag=node["m_MetaFlag"])
                for node in nodes
            ])
        fields = obj.read_typetree(nodes=layouts[kind])
        objects.append({
            "id": f"{obj.assets_file.name}:{obj.path_id}",
            "type": kind,
            "fields": pointer_refs(fields, obj.assets_file),
        })
    return {"unity_version": unity_version, "hashes": hashes, "objects": objects}


def extract(root, destination):
    catalogue = read_catalogue(root)
    data = json.dumps(catalogue, ensure_ascii=False, allow_nan=False).encode("utf-8")
    binding = {
        "asset_sha256": sha256(data),
        "unity_version": catalogue["unity_version"],
        "game_hashes": catalogue["hashes"],
    }
    destination.mkdir(parents=True, exist_ok=True)
    (destination / "data.json").write_bytes(data)
    (destination / "binding.json").write_text(json.dumps(binding, indent=2) + "\n", encoding="utf-8")
    print(f"Extracted {len(catalogue['objects'])} records to {destination.resolve()}")
