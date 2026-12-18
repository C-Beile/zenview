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
        # Die EXEs müssen auch unter Windows 10 starten: mfsensorgroup.dll (virtuelle Kameras, nur Windows 11) darf
        # nur zur Laufzeit geladen werden – statisch importieren darf sie ausschließlich die Kamera-DLL.
        if d.startswith("mfsensorgroup") and path.lower().endswith(".exe"):
            print(f"FEHLER {path}: importiert {d} statisch (läuft dann nicht unter Windows 10)")
            failed = True
        if d.startswith(BAD_DLLS):
            print(f"FEHLER {path}: benötigt Laufzeit-DLL {d}")
            failed = True
sys.exit(1 if failed else 0)
