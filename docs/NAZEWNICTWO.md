# Nazwy plików i folderów / Naming files and folders

[Polski](#polski) · [English](#english)

## Polski

LisekMovie czyta nazwy tak, jak zapisują je Jellyfin, Plex, Kodi, Sonarr
i Radarr oraz wydania z sieci. Nie trzeba niczego przemianowywać, żeby zacząć.
Ten dokument opisuje, co daje najpewniejsze wyniki i co robi Lisek, gdy nazwy
są różne.

### Zalecany układ

```text
Seriale/
  Breaking Bad (2008) [tvdbid-81189]/
    Season 01/
      Breaking Bad S01E01.mkv
      Breaking Bad S01E02-E03.mkv      jeden plik, dwa odcinki
    Specials/
      Breaking Bad S00E01.mkv
Filmy/
  The Matrix (1999) [imdbid-tt0133093]/
    The Matrix (1999).mkv
    The Matrix (1999) - 4K.mkv         druga wersja tego samego filmu
    The Matrix (1999)-trailer.mkv      pomijany
```

Każdy serial ma własny folder w folderze biblioteki. Rok w nawiasie odróżnia
produkcje o tym samym tytule, a identyfikator w nazwie usuwa wszelkie
wątpliwości.

### Rozpoznawane zapisy

| Co | Przykłady |
|---|---|
| Odcinek | `S01E02`, `s01.e02`, `1x02`, `Season 1 Episode 2`, `Episode 2`, `E02`, `02 - Tytuł`, `102` |
| Kilka odcinków w pliku | `S01E01E02`, `S01E01-E03`, `S01E01-03`, `1x01-1x02` |
| Program codzienny | `2024-03-05`, `2024.03.05`, `05.03.2024` (sezon to rok, odcinek to miesiąc i dzień) |
| Anime | `[Grupa] Naruto - 120 [1080p][ABCD1234]`, `Naruto - 120v2`, `Naruto S2 - 05` (numeracja ciągła trafia do sezonu 1) |
| Folder sezonu | `Season 1`, `S01`, `1`, `Staffel 1`, `Saison 1`, `Temporada 1`, `Sezon 1`, `Сезон 1`, `第1季`, `シーズン1`, `시즌 1`, `1. évad` i inne |
| Odcinki specjalne | `Specials`, `Season 0`, `OVA`, `Sonderfolgen` i inne: sezon 0 |
| Film | `Tytuł (1999)`, `Tytuł [1999]`, `Tytuł.1999.1080p.BluRay.x264-GRP`, `Tytuł_(1999)` |

Listy słów są w kodzie jednym zbiorem danych
(`lisek-library/src/naming/season.rs`). Brakujący język to jedno słowo do
dopisania.

### Identyfikatory w nazwach

| Usługa | Zapis |
|---|---|
| IMDb | `[imdbid-tt0133093]`, `{imdb-tt0133093}`, samo `tt0133093` |
| TMDB | `[tmdbid-603]`, `[tmdbid=603]`, `{tmdb-603}` |
| TheTVDB | `[tvdbid-81189]`, `{tvdb-81189}` |
| aniDB, AniList, MyAnimeList | `[anidbid-23]`, `[anilist-20]`, `[mal-20]` |

Lisek pyta najpierw o ten identyfikator, a dopiero potem o tytuł. Zapisuje go
też wtedy, gdy żaden dostawca niczego nie znalazł. Identyfikator serialu działa
w nazwie jego folderu; ten sam identyfikator we wszystkich plikach folderu
działa tak samo. IMDb w nazwie jednego odcinka dotyczy tylko tego odcinka.
Wtyczki pytane są w kolejności z listy w panelu. IMDb i OMDb podają tylko
angielski tytuł i nie znają kolekcji: jedno i drugie uzupełnia następna wtyczka
z listy, a gdy żadna nie zna tytułu w języku metadanych, zostaje ten z nazwy.

TMDB i TheTVDB numerują osobno: 319295 to w TheTVDB „Złomowisko PL”, a w TMDB
holenderski serial z 1994 roku. Jeśli numer w nazwie prowadzi do produkcji
o innym tytule i z innego roku, Lisek szuka tej, którą nazwa opisuje: pod tym
samym numerem w drugiej usłudze, pod innym identyfikatorem z nazwy, a na końcu
po tytule i roku. Gdy ją znajdzie, pomija błędny numer i pokazuje go w panelu
„Problemy z biblioteką”. Gdy nie znajdzie, zostaje przy numerze.

### Skąd Lisek wie, że to jeden serial

Kolejność jest zawsze ta sama:

1. serial, w którym pliki tego folderu już są (serial przemianowany, dopasowany
   ręcznie albo scalony zatrzymuje swój folder),
2. identyfikator w nazwie folderu,
3. folder serialu: wszystkie pliki w nim i w jego sezonach to jeden serial, bez
   względu na to, jak nazywają się pliki,
4. tytuł, z rokiem, jeśli jest w nazwie; dla plików leżących luzem decydują ich
   własne nazwy.

Tytuły są porównywane bez wielkości liter, znaków diakrytycznych, odstępów
i znaków przestankowych, w każdym alfabecie. „Złomowisko PL”, `złomowiskopl`
i `Zlomowisko.PL` to jeden serial. Znaki zapisane inaczej na macOS (NFD) i na
Windows (NFC) też są tym samym. „Battlestar Galactica (1978)” i „(2003)” to dwa
seriale.

Na ekranie widać tytuł z folderu, a po pewnym dopasowaniu tytuł od dostawcy
w języku metadanych (można to wyłączyć w ustawieniach sprawdzania). Tytuł
wpisany ręcznie zawsze zostaje.

### Foldery biblioteki

- Ten sam folder dodany na dwa sposoby (`/mnt/tv` i `/mnt/tv/`, dowiązanie do
  niego, folder w folderze) jest skanowany raz.
- Dowiązania symboliczne wewnątrz biblioteki nie są śledzone, bo odtwarzacz nie
  otwiera plików spoza jej folderów. Dodaj folder docelowy jako kolejny folder
  biblioteki.
- Pliki `-trailer`, `-sample`, `-behindthescenes`, `-featurette` i podobne oraz
  foldery `Extras`, `Featurettes`, `Trailers`, `Sample`, `Behind The Scenes`
  i podobne są pomijane.

### Kilka wersji jednego filmu lub odcinka

Skan pokazuje dwa pliki jednego filmu jako dwie pozycje i zgłasza je jako
duplikat. Po scaleniu jest jedna pozycja, a jej strona pozwala wybrać plik
(1080p, 4K, wersja reżyserska). Postęp jest wspólny. „Rozdziel” na tej stronie
robi z wersji znowu osobną pozycję. `CD1` i `CD2` to części, nie wersje:
zostają osobno.

### „Nowy” i data dodania

Plakietkę „Nowy” mają pozycje znalezione po zakończeniu pierwszego skanu
biblioteki, przez 7 dni. Świeżo podłączona kolekcja nie jest tysiącem nowości.

W „Ostatnio dodane” na stronie głównej nowo podłączona biblioteka ma jednak
swoje miejsce: przez 7 dni od pierwszego skanu jej najnowsze pozycje przeplatają
się z resztą. Potem decyduje już tylko data dodania.

Datę dodania nowych pozycji wybiera się w **Biblioteki → Edytuj**:

| Ustawienie | Data |
|---|---|
| Automatycznie (domyślnie) | w pierwszym skanie data modyfikacji pliku, później chwila znalezienia |
| Zawsze data modyfikacji pliku | także przy następnych skanach |
| Zawsze chwila znalezienia przez skan | także w pierwszym skanie |

Istniejące daty zmienia tylko przycisk „Przelicz daty istniejących pozycji”
w tym samym oknie. Aktualizacja Liska ich nie rusza.

### Panel „Problemy z biblioteką”

**Panel administratora → Ostrzeżenia.** Lisek sprawdza bibliotekę po każdym
skanie i po kliknięciu „Sprawdź ponownie”. Naprawione problemy znikają same.
Ukryte zostają ukryte, dopóki nie klikniesz „Pokaż znowu”.

| Grupa | Co zawiera | Co można zrobić |
|---|---|---|
| Podejrzane duplikaty | ten sam identyfikator, folder lub tytuł; kilka plików jednego odcinka | scalić, oznaczyć „To nie duplikat” |
| Nierozpoznane tytuły | żaden dostawca ich nie zna (widać, o co Lisek pytał) albo dopasowanie ma inny tytuł i rok niż nazwa | dopasować ręcznie, zmienić tytuł |
| Brak grafiki | brak plakatu; tło i logo tylko informacyjnie | dodać grafikę |
| Błędy odczytu plików | plik ucięty, uszkodzony, bez prawa odczytu, nieobsługiwany kodek | sprawdzić ponownie |
| Podejrzane nazewnictwo | plik bez numeru odcinka, film wśród seriali, odcinek wśród filmów, zwiastun jako pozycja, identyfikator innej produkcji w nazwie, folder z archiwami zamiast wideo, luki w numeracji (informacyjnie) | poprawić nazwę i przeskanować |

**Scalanie** zaczyna się od podglądu: która pozycja zostaje, ile odcinków
przejdzie, co mają na nich widzowie i które odcinki są w obu. Zostaje pozycja
edytowana ręcznie, potem ta z większą liczbą odcinków, potem starsza; można
wskazać inną. Postęp, obejrzane, „Moja lista”, statystyki, kolekcje,
playlisty, ramówki TV i ręczne edycje przechodzą. Żaden plik na dysku nie jest
zmieniany ani usuwany. Lisek zapamiętuje scalenie, więc następny skan nie
odtworzy duplikatu.

Scalone pliki filmu lub odcinka można rozdzielić. Scalenia dwóch seriali nie da
się cofnąć jednym kliknięciem. Przed „Scal wszystkie pewne duplikaty” Lisek
zapisuje kopię bazy w `config/backups` (pięć ostatnich), jeśli na serwerze jest
`pg_dump`. W Dockerze go nie ma: panel mówi o tym wprost i podaje gotowe
polecenie. Odtwarzanie kopii: [BACKUP_ODTWARZANIE.md](BACKUP_ODTWARZANIE.md).

Nic nie jest scalane samo, z jednym wyjątkiem: dwa seriale, które utworzył ten
sam trwający skan i które dostały jeden identyfikator, są łączone od razu, jeśli
nie mają wspólnych odcinków ani niczyich danych.

**Biblioteka z wcześniejszej wersji.** Aktualizacja niczego nie scala ani nie
usuwa. Zalecana kolejność:

1. Zaktualizuj Liska i przeskanuj bibliotekę. Skan przypisuje pliki do folderów
   i rozdziela seriale, które starsza wersja złączyła z kilku produkcji (na
   przykład dwa seriale o tym samym tytule z różnych lat). Nie rusza seriali,
   które ktoś edytował, dopasował ręcznie albo scalił.
2. Otwórz **Ostrzeżenia → Problemy z biblioteką → Podejrzane duplikaty**.
3. Obejrzyj podgląd i scal, pojedynczo albo wszystkie pewne razem.

### Dziennik zdarzeń

FFmpeg potrafi wypisać tysiące uwag o jednym pliku. Lisek zapisuje jeden wpis na
uruchomienie narzędzia: `ERROR`, gdy zadanie się nie udało, `WARN`, gdy się
udało z uwagami, i liczbę ostrzeżeń przy pliku (panel pokazuje pliki od 500).
Pełna treść jest na poziomie `debug` (`LISEK_LOG_LEVEL=debug`). Własne wzorce do
pominięcia: `LISEK_FFMPEG_NOISE="pierwszy tekst|drugi tekst"`.

## English

LisekMovie reads names the way Jellyfin, Plex, Kodi, Sonarr, Radarr and scene
releases write them. Nothing has to be renamed to start. This document says what
gives the surest results and what Lisek does when names differ.

### Recommended layout

```text
Series/
  Breaking Bad (2008) [tvdbid-81189]/
    Season 01/
      Breaking Bad S01E01.mkv
      Breaking Bad S01E02-E03.mkv      one file, two episodes
    Specials/
      Breaking Bad S00E01.mkv
Films/
  The Matrix (1999) [imdbid-tt0133093]/
    The Matrix (1999).mkv
    The Matrix (1999) - 4K.mkv         another version of the same film
    The Matrix (1999)-trailer.mkv      left out
```

Every series has a folder of its own in the library's folder. A year in brackets
tells productions of one title apart, and an id in the name removes all doubt.

### What is recognised

| What | Examples |
|---|---|
| Episode | `S01E02`, `s01.e02`, `1x02`, `Season 1 Episode 2`, `Episode 2`, `E02`, `02 - Title`, `102` |
| Several episodes in a file | `S01E01E02`, `S01E01-E03`, `S01E01-03`, `1x01-1x02` |
| Daily show | `2024-03-05`, `2024.03.05`, `05.03.2024` (the season is the year, the episode the month and day) |
| Anime | `[Group] Naruto - 120 [1080p][ABCD1234]`, `Naruto - 120v2`, `Naruto S2 - 05` (absolute numbers go to season 1) |
| Season folder | `Season 1`, `S01`, `1`, `Staffel 1`, `Saison 1`, `Temporada 1`, `Sezon 1`, `Сезон 1`, `第1季`, `シーズン1`, `시즌 1`, `1. évad` and more |
| Specials | `Specials`, `Season 0`, `OVA`, `Sonderfolgen` and more: season 0 |
| Film | `Title (1999)`, `Title [1999]`, `Title.1999.1080p.BluRay.x264-GRP`, `Title_(1999)` |

The word lists are plain data in the code
(`lisek-library/src/naming/season.rs`). A missing language is one word to add.

### Ids in names

| Service | Written as |
|---|---|
| IMDb | `[imdbid-tt0133093]`, `{imdb-tt0133093}`, `tt0133093` alone |
| TMDB | `[tmdbid-603]`, `[tmdbid=603]`, `{tmdb-603}` |
| TheTVDB | `[tvdbid-81189]`, `{tvdb-81189}` |
| aniDB, AniList, MyAnimeList | `[anidbid-23]`, `[anilist-20]`, `[mal-20]` |

Lisek asks for this id first and for the title only then. The id is kept even
when no provider found anything. The id of a series belongs in the name of its
folder; the same id in every file of the folder works too. An IMDb id in the name
of one episode is that episode's only.
The plugins are asked in the order of the panel's list. IMDb and OMDb give only
the English title and know no collections: the next plugin of the list fills in
both, and when none knows a title in the metadata language, the one in the name
stays.

TMDB and TheTVDB number on their own: 319295 is "Złomowisko PL" at TheTVDB and
a Dutch series of 1994 at TMDB. When the number in a name leads to a production
of another title and another year, Lisek looks for the one the name describes:
under the same number at the other service, under another id in the name, and
last by title and year. When it finds that one, it does without the wrong number
and shows it under "Library problems". When it does not, it keeps to the number.

### How Lisek knows that it is one series

The order is always the same:

1. the series the files of that folder are in already (a series renamed, matched
   by hand or merged keeps its folder),
2. an id in the folder's name,
3. the folder of the series: all files in it and in its seasons are one series,
   whatever the files are called,
4. the title, with a year if the name has one; loose files go by their own names.

Titles are compared without letter case, accents, spaces and punctuation, in
every script. "Złomowisko PL", `złomowiskopl` and `Zlomowisko.PL` are one series.
Letters stored differently on macOS (NFD) and Windows (NFC) are the same too.
"Battlestar Galactica (1978)" and "(2003)" are two series.

The title on screen is the folder's, and after a certain match the provider's
title in the metadata language (this can be switched off in the check settings).
A title typed by hand always stays.

### Library folders

- One folder added in two ways (`/mnt/tv` and `/mnt/tv/`, a link to it, a folder
  inside a folder) is scanned once.
- Symbolic links inside a library are not followed, because the player opens no
  file outside its folders. Add the folder they point to as another folder of
  the library.
- Files ending in `-trailer`, `-sample`, `-behindthescenes`, `-featurette` and
  the like, and folders `Extras`, `Featurettes`, `Trailers`, `Sample`,
  `Behind The Scenes` and the like are left out.

### Several versions of a film or episode

A scan shows two files of one film as two items and reports them as a duplicate.
Merged, they are one item whose page offers the file to play (1080p, 4K,
director's cut). Progress is shared. "Separate" on that page makes a version an
item of its own again. `CD1` and `CD2` are parts, not versions, and stay apart.

### "New" and the date added

The "New" badge is for items found after the first scan of a library had ended,
for 7 days. A collection that was just connected is not a thousand novelties.

Even so, a library that was just connected has a place of its own in "Recently
added" on the home page: for 7 days after its first scan its newest items take
turns with the rest. After that only the date added counts.

The date added of new items is chosen in **Libraries → Edit**:

| Setting | Date |
|---|---|
| Automatic (default) | the file's modification date in the first scan, the moment it is found later |
| Always the file's modification date | in later scans too |
| Always the moment a scan finds it | in the first scan too |

Dates that exist change only with "Recalculate the dates of existing items" in
the same window. Updating Lisek does not touch them.

### The "Library problems" panel

**Admin panel → Warnings.** Lisek checks a library after every scan and on
"Check again". Repaired problems disappear by themselves. Hidden ones stay hidden
until "Show again".

| Group | What is in it | What to do |
|---|---|---|
| Possible duplicates | the same id, folder or title; several files of one episode | merge, or "Not a duplicate" |
| Unrecognised titles | no provider knows them; what Lisek asked for is shown | match by hand, edit the title |
| Missing pictures | no poster; backdrops and logos for information only | add pictures |
| Files that cannot be read | cut off, damaged, no permission, an unsupported codec | check again |
| Odd names | no episode number, a film among series, an episode among films, a trailer as an item, archives instead of video, gaps in numbering (for information) | correct the name and scan |

**Merging** starts with a preview: which item stays, how many episodes go over,
what people have on them, which episodes are in both. The one edited by hand
stays, then the one with more episodes, then the older one; you can choose
another. Progress, watched marks, My list, statistics, collections,
playlists, TV schedules and manual edits go over. No file on the disk is changed
or deleted. Lisek remembers the merge, so the next scan does not bring the
duplicate back.

Merged files of a film or episode can be taken apart. Two merged series cannot be
with one click. Before "Merge all certain duplicates" Lisek writes a copy of the
database to `config/backups` (the last five) if the server has `pg_dump`. The
Docker image has none: the panel says so and shows the command to run. Restoring
a copy: [BACKUP_ODTWARZANIE.md](BACKUP_ODTWARZANIE.md) (Polish).

Nothing is merged by itself, with one exception: two series created by the same
running scan that got one id are joined at once if they share no episode and
nobody has any data on them.

**A library from an earlier version.** The update merges and removes nothing. The
recommended order:

1. Update Lisek and scan the library. The scan assigns the files to their folders
   and takes apart series that an older version made of several productions (two
   series of one title from different years, for example). Series somebody
   edited, matched by hand or merged are left alone.
2. Open **Warnings → Library problems → Possible duplicates**.
3. Look at the preview and merge, one by one or all certain ones together.

### The log

FFmpeg can write thousands of remarks about one file. Lisek writes one entry per
run of a tool: `ERROR` when the task failed, `WARN` when it worked with remarks,
and the number of warnings next to the file (the panel lists files from 500). The
full text is at the `debug` level (`LISEK_LOG_LEVEL=debug`). More patterns to
count as noise: `LISEK_FFMPEG_NOISE="first text|second text"`.
