# Dane z wtyczek: co już mamy i co można pokazać (Faza 50)

Wtyczki zapisują w tabeli `item_external_metadata` to, czego Lisek jeszcze nigdzie nie pokazuje. Ten dokument mówi, co
tam jest, ile kosztuje i do czego się przyda.

## Jak to działa

- Jeden wiersz to pozycja, wtyczka, rodzaj danych (`kind`) i język. Serial trzyma dane przy swoim pierwszym odcinku,
  ale odczytać je można przez dowolny odcinek.
- **Koszt 0:** dane przychodzą w zapytaniu, które i tak jest wykonywane. Są zapisywane zawsze.
- **Osobne zapytanie:** domyślnie wyłączone. Administrator włącza rodzaj w panelu (Wtyczki → „Pobieraj rozszerzone
  metadane"). Pobieranie idzie w tle, na końcu odświeżania, najwyżej 50 tytułów na rodzaj w jednym przebiegu.
- Wpis jest świeży przez 30 dni. Jeden wpis ma najwyżej 256 KB, większy jest pomijany z ostrzeżeniem w logu.
- „Popraw dopasowanie" usuwa dane poprzedniego tytułu. Usunięcie pozycji usuwa jej dane.
- Obrazy to tylko adresy, bez pobierania plików.
- Odczyt: `GET /api/admin/media/{id}/external-metadata` (tylko administrator) albo edytor metadanych → „Dane z wtyczek".

Nowy rodzaj danych nie wymaga migracji: wystarczy, że wtyczka go wyśle.

## Tabela

Kolumna „zapis": **tak** = zapisywane od tej fazy, **opcja** = po włączeniu w panelu, **nie** = tylko możliwość na później.

### TMDB

| Dane | Punkt API | Koszt | Zapis | Pomysł na użycie | Regulamin |
|---|---|---|---|---|---|
| Zwiastuny i klipy (`videos`) | `append_to_response=videos` | 0 | tak | przycisk „Zwiastun" na stronie tytułu | odtwarzanie z YouTube łączy przeglądarkę widza z Google: zapytać o zgodę |
| Tytuły w innych krajach (`titles`) | `alternative_titles` | 0 | tak | wyszukiwanie po tytule obcym | podpis TMDB |
| Polecane (`recommendations`) | `recommendations` | 0 | tak | rząd „Podobne, które masz w bibliotece" | podpis TMDB |
| Gdzie obejrzeć (`watch_providers`) | `watch/providers` | 0 | tak (kraj języka, PL, US, GB, DE) | informacja „dostępne też w…" | **wymaga podpisu JustWatch** obok danych |
| Linki i ID (`external_links`) | `external_ids` | 0 | tak | linki do IMDb, Wikidata, serwisów społecznościowych | |
| Fakty (`facts`) | szczegóły | 0 | tak | status serialu, następny odcinek, budżet, stacje, kraje | |
| Wszystkie obrazy (`images`) | `/images` | 1 zapytanie na tytuł | opcja | wybór plakatu i tła w edytorze, jak przy sezonach | obrazów nie hotlinkować masowo |
| Recenzje | `/reviews` | 1 zapytanie | nie | | treści użytkowników, prawa autorów |
| Słowa kluczowe | `keywords` | 0 | już pokazywane jako tagi | | |

### TheTVDB

| Dane | Punkt API | Koszt | Zapis | Pomysł na użycie | Regulamin |
|---|---|---|---|---|---|
| Postacie i aktorzy (`characters`) | `/extended` | 0 | tak | obsada, gdy TMDB jest wyłączone | wymagany podpis TheTVDB |
| Zwiastuny (`videos`) | `/extended` | 0 | tak | jak wyżej | |
| Aliasy i tłumaczenia (`titles`) | `/extended?meta=translations` | 0 | tak | wyszukiwanie | |
| Firmy i stacje (`companies`) | `/extended` | 0 | tak | filtr „stacja" | |
| Kategorie wiekowe (`content_ratings`) | `/extended` | 0 | tak | kontrola rodzicielska dla krajów bez danych TMDB | |
| Inne ID (`external_links`) | `/extended` | 0 | tak | łączenie z innymi bazami | |
| Obrazy (`images`) | `/extended` | 0 | tak (10 na typ, adresy) | banery, alternatywne plakaty | |
| Fakty (`facts`) | `/extended` | 0 | tak | dni emisji, status | |

### AniList

| Dane | Punkt API | Koszt | Zapis | Pomysł na użycie | Regulamin |
|---|---|---|---|---|---|
| Powiązania (`relations`) | GraphQL | 0 | tak | „Kolejność oglądania" (prequel, sequel, film) | zakaz masowego zbierania i używania jako kopii bazy |
| Tytuły i synonimy (`titles`) | GraphQL | 0 | tak | wyszukiwanie | |
| Postacie i głosy (`characters`), ekipa (`staff`) | GraphQL | 0 | tak | strona postaci, lektorzy japońscy | |
| Emisja (`airing`) | GraphQL | 0 | tak | „Następny odcinek za 3 dni" | |
| Odcinki w serwisach (`streaming_episodes`) | GraphQL | 0 | tak | tytuły odcinków, gdy nie ma innej wtyczki | |
| Polecane, linki, zwiastun, fakty | GraphQL | 0 | tak | jak przy TMDB | |

### aniDB

| Dane | Punkt API | Koszt | Zapis | Pomysł na użycie | Regulamin |
|---|---|---|---|---|---|
| Powiązania, tytuły, ekipa, postacie, fakty | `request=anime` | 0 | tak | jak przy AniList; ID MyAnimeList do łączenia | obowiązkowa pamięć podręczna, najwyżej 1 strona na 2 s |

### OMDb

| Dane | Punkt API | Koszt | Zapis | Pomysł na użycie | Regulamin |
|---|---|---|---|---|---|
| Rotten Tomatoes, Metacritic, głosy IMDb (`ratings`) | `?i=` | 0 | tak | oceny obok oceny TMDB | CC BY-NC 4.0, tylko niekomercyjnie |
| Reżyser, scenariusz, aktorzy (`staff`) | `?i=` | 0 | tak | uzupełnienie obsady | |
| Nagrody, wpływy z kin, kraj, liczba sezonów (`facts`) | `?i=` | 0 | tak | „4 Oscary" pod opisem | |

### IMVDb

| Dane | Punkt API | Koszt | Zapis | Pomysł na użycie | Regulamin |
|---|---|---|---|---|---|
| Ekipa teledysku (`staff`), źródła wideo (`videos`), fakty | `include=` | 0 | tak | reżyser i kraj teledysku | nie wolno budować konkurencyjnej bazy teledysków |

### Bez danych dodatkowych

- **IMDb:** źródło nieoficjalne, świadomie nie rozszerzane.
- **aniSearch, VGMdb, TheAudioDB:** szkielety. TheAudioDB dałoby zdjęcia artystów, biografie i okładki albumów, ale
  `lisek-plugin-api` nie zna jeszcze rodzajów muzycznych.
- **Teksty piosenek:** nie pobieramy (prawa autorskie).

## Co pokazać najpierw

1. **Oceny z OMDb** obok obecnej oceny. Dane są, praca tylko w widoku.
2. **„Polecane, które masz"**: `recommendations` ograniczone do tytułów z biblioteki.
3. **Następny odcinek** (`facts.next_episode_to_air` z TMDB, `airing.next` z AniList) na stronie serialu.
4. **Kolejność oglądania anime** z `relations`.
5. **Zwiastun**, po decyzji o prywatności (YouTube).
6. **Wyszukiwanie po tytułach obcych** z `titles`.

Zanim klienci dostaną te dane, trzeba dodać osobny punkt API dla widza (obecny jest tylko dla administratora) i sprawdzić
w nim ograniczenia wiekowe, tak jak przy stronie tytułu.
