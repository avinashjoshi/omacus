"""Check the linked bytes, not just the source dependency graph."""

from pathlib import Path
import sys
from zipfile import ZipFile


vectors = Path(__file__).with_name("vectors.json").read_bytes()
app = Path(sys.argv[1])
if app.is_dir():
    assert (app / "Omacus").is_file()
    for item in app.rglob("*"):
        assert item.suffix != ".xctest", item
        if item.is_file():
            assert vectors not in item.read_bytes(), item
else:
    library = "lib/x86_64/libsignatures.so"
    notebook = "lib/x86_64/libnotebook.so"
    with ZipFile(app) as ordinary, ZipFile(sys.argv[2]) as fixture:
        assert library not in ordinary.namelist()
        assert ordinary.read(notebook) == fixture.read(notebook)
        for item in ordinary.namelist():
            assert vectors not in ordinary.read(item), item
        assert vectors in fixture.read(library)
