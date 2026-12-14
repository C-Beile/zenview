"""CI-Prüfung der gebauten Windows-EXEs: keine Admin-Anforderung, keine VC++-Runtime-Abhängigkeit."""
import sys
import pefile

BAD_DLLS = ("vcruntime", "msvcp", "ucrtbase", "api-ms-win-crt")
failed = False
for path in sys.argv[1:]:
    data = open(path, "rb").read()
    for token in (b"requireAdministrator", b"highestAvailable"):
        if token in data:
            print(f"FEHLER {path}: Manifest verlangt Erhöhung ({token.decode()})")
            failed = True
    pe = pefile.PE(path)
    dlls = sorted({e.dll.decode().lower() for e in getattr(pe, "DIRECTORY_ENTRY_IMPORT", [])})
    print(f"{path}: importiert {len(dlls)} DLLs")
    for d in dlls:
        print("   ", d)
        if d.startswith(BAD_DLLS):
            print(f"FEHLER {path}: benötigt Laufzeit-DLL {d}")
            failed = True
sys.exit(1 if failed else 0)
