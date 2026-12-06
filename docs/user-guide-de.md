# RetroGameSync – Anleitung (Testversion)

RetroGameSync sichert die Spielstände deiner PS2-Speicherkarten aus dem Emulator PCSX2. Jede
gesicherte Version bleibt erhalten und lässt sich jederzeit zurückholen. Auf Wunsch startet
RetroGameSync auch gleich das passende Spiel und sichert vorher und nachher automatisch.

> **Testversion:** RetroGameSync ist noch in Entwicklung. Es geht sehr vorsichtig mit deinen
> Spielständen um, aber bitte melde jedes merkwürdige Verhalten (siehe „Wenn etwas nicht klappt“).

## Was du brauchst

- Windows 10 oder 11
- PCSX2 (ab Version 2.0), das du mindestens einmal gestartet hast

## Installieren

1. Starte `RetroGameSync_…_x64-setup.exe`.
2. Windows zeigt eventuell „Der Computer wurde durch Windows geschützt“. Das liegt daran, dass die
   Testversion noch nicht digital signiert ist. Klicke auf **Weitere Informationen** und dann auf
   **Trotzdem ausführen** – aber nur, wenn du die Datei direkt von uns bekommen hast.
3. Folge dem Installer. Administratorrechte sind nicht nötig.

## Beim ersten Start

RetroGameSync fragt, welcher PCSX2-Ordner gesichert werden soll. Normalerweise ist das der
**Standardordner von PCSX2** (`Dokumente\PCSX2`). Wenn du PCSX2 woanders eingerichtet hast,
wähle **Anderen Ordner wählen…** und dann den Ordner `PCSX2` mit den Unterordnern `inis` und
`memcards`.

Bis du auf **Diesen Ordner verwenden** klickst, wird nichts gesichert oder verändert. Danach legt
RetroGameSync gleich eine erste Sicherung an.

## Spielen

1. Öffne **Spiele** links in der Leiste. Dort stehen alle Spiele aus der Spieleliste von PCSX2.
2. Klicke bei einem Spiel auf **Spielen**. RetroGameSync sichert zuerst alle Spielstände, startet
   dann PCSX2 mit diesem Spiel.
3. Spiele wie gewohnt und lade deinen Spielstand im Spiel.
4. Beende PCSX2. RetroGameSync sichert die Spielstände automatisch noch einmal.

Taucht ein Spiel nicht auf, richte in PCSX2 unter *Einstellungen › Spieleliste* deinen
Spieleordner ein. Bei einem Spielstand ohne erkanntes Spiel kannst du mit **Spiel wählen…** die
Spieldatei selbst angeben.

Du kannst PCSX2 auch weiterhin direkt starten. Dann sichert RetroGameSync nicht automatisch –
klicke danach einfach auf **Jetzt sichern**.

## Sichern

**Jetzt sichern** oben rechts sichert alle Speicherkarten. Das geht nur, wenn PCSX2 beendet ist,
damit keine halb geschriebenen Daten gesichert werden. Es entsteht nur dann eine neue Version,
wenn sich wirklich etwas geändert hat.

## Einen alten Spielstand zurückholen

1. Links unter **Speicherkarten** die Karte öffnen und den Spielstand anklicken.
2. Bei der gewünschten Version auf **Wiederherstellen…** klicken und bestätigen.

Der aktuelle Stand wird vorher immer als eigene Version gesichert. Du kannst das Zurückholen also
selbst wieder rückgängig machen.

**Wichtig bei Kartendateien** (Speicherkarten, die eine einzelne `.ps2`-Datei sind): Hier wird
immer die ganze Karte gesichert und zurückgeholt. Eine ältere Version bringt alle Spielstände auf
dieser Karte in den damaligen Zustand zurück. Bei **Ordnerkarten** geht das pro Spielstand.

## Einstellungen

Unter **Einstellungen** siehst und änderst du:

- den PCSX2-Ordner und das PCSX2-Programm,
- wie Spiele gestartet werden: im Vollbild, ohne BIOS-Startbild, im Big-Picture-Modus von PCSX2,
  und auf Wunsch weitere PCSX2-Optionen. Auflösung und Grafik stellst du in PCSX2 selbst ein
  (*Einstellungen › Grafik*, z. B. „Interne Auflösung“) – dafür gibt es keine Startoption,
- wo die Sicherungen liegen und wie viel Platz sie belegen,
- die Protokolldatei.

Gesicherte Versionen werden nie automatisch gelöscht. RetroGameSync verändert nie die
Einstellungen von PCSX2.

## Wenn etwas nicht klappt

- **„PCSX2 läuft“:** Sichern und Wiederherstellen gehen nur bei beendetem PCSX2. Schließe alle
  PCSX2-Fenster und klicke auf das Aktualisieren-Symbol.
- **„Bitte prüfen“ in der Leiste:** RetroGameSync hat etwas gefunden, das es nicht selbst lösen
  will, zum Beispiel Reste nach einem Absturz von PCSX2. Dort wird nichts automatisch verändert.
- **Fehler melden:** Öffne *Einstellungen › Protokolldatei › Öffnen* und schicke die Datei mit
  einer kurzen Beschreibung mit. Die Datei enthält Ordnernamen und Fehlermeldungen, aber keine
  Spielstände.

## Deinstallieren

Über *Windows-Einstellungen › Apps*. Deine Sicherungen bleiben dabei erhalten (Ordner
`%LOCALAPPDATA%\RetroGameSync`). Lösche diesen Ordner erst, wenn du die Sicherungen sicher nicht
mehr brauchst.

## Lizenz

RetroGameSync ist freie Software unter der GNU Affero General Public License, Version 3 oder neuer.
PCSX2 ist ein eigenständiges Projekt. RetroGameSync enthält weder BIOS-Dateien noch Spiele.
