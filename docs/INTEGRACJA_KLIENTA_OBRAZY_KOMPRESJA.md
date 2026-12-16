# Integracja klienta: warianty obrazów i kompresja (Faza 41)

Dotyczy aplikacji Android, iOS i Desktop. Kontrakt serwera opisuje rozdział 7
w `API_KLIENTOW.md`. Ten dokument pokazuje, jak z niego skorzystać. Obie
rzeczy są opcjonalne: klient bez zmian działa jak dotąd.

## 1. Kiedy korzystać

Raz, przy połączeniu z serwerem, wywołaj `GET /api/client/hello`:

```json
{
  "features": ["...", "image_variants", "http_compression"],
  "image_variants": [342, 500, 780, 1280]
}
```

- Jest `image_variants`: dopisuj `?w=` do adresów obrazów.
- Nie ma go (starszy serwer): używaj adresów bez zmian.

## 2. Dobór szerokości

Weź szerokość, w jakiej obraz jest pokazywany, w pikselach ekranu (dp × gęstość
albo punkty × skala). Wybierz najmniejszy krok, który jest od niej nie mniejszy.
Gdy obraz jest szerszy niż 1280 px (tło na cały ekran TV), wysyłaj adres bez `w`.

```text
krok = min { s z image_variants : s >= szerokość_na_ekranie }
adres = poster_url + (poster_url zawiera '?' ? '&' : '?') + "w=" + krok
```

Typowe wartości:

| Element | Szerokość | `w` |
|---|---|---|
| Plakat w siatce, telefon (110 dp × 3) | 330 px | 342 |
| Plakat w siatce, TV 1080p (200 px) | 200 px | 342 |
| Karta poziomego tła (288 dp × 2,6) | 750 px | 780 |
| Miniatura odcinka (160 dp × 3) | 480 px | 500 |
| Okładka albumu w szczegółach (300 dp × 3) | 900 px | 1280 |
| Tło na całym ekranie TV 4K | 3840 px | bez `w` |

Pytaj tylko o kroki z listy. Każda inna wartość serwer zaokrągli w górę, ale
cache klienta trzymałby wtedy kilka adresów tego samego obrazu.

## 3. Android

### Coil (Compose)

```kotlin
fun sized(url: String, widthPx: Int, steps: List<Int>): String {
    val step = steps.filter { it >= widthPx }.minOrNull() ?: return url
    return url + (if ('?' in url) "&" else "?") + "w=$step"
}

BoxWithConstraints {
    val px = with(LocalDensity.current) { maxWidth.roundToPx() }
    AsyncImage(
        model = ImageRequest.Builder(LocalContext.current)
            .data(baseUrl + sized(item.posterUrl, px, server.imageVariants))
            .build(),
        contentDescription = null,
    )
}
```

Glide: `Glide.with(view).load(baseUrl + sized(url, view.width, steps))`.
Jeśli w momencie ładowania szerokość nie jest znana, użyj stałej ze
specyfikacji karty.

### Kompresja

OkHttp sam dodaje `Accept-Encoding: gzip` i sam rozpakowuje odpowiedź, więc
nie trzeba nic zmieniać. Nie ustawiaj tego nagłówka ręcznie: OkHttp nie
rozpakowałby wtedy odpowiedzi. Brotli wymaga `okhttp-brotli` i interceptora
`BrotliInterceptor`; to opcja, gzip w zupełności wystarcza.

ExoPlayer (strumienie i Range) nie jest objęty kompresją, bo serwer jej tam
nie stosuje.

## 4. iOS

```swift
func sized(_ url: String, width: CGFloat, scale: CGFloat, steps: [Int]) -> String {
    let px = Int((width * scale).rounded(.up))
    guard let step = steps.filter({ $0 >= px }).min() else { return url }
    return url + (url.contains("?") ? "&" : "?") + "w=\(step)"
}

AsyncImage(url: URL(string: base + sized(item.posterUrl, width: 120,
                                          scale: UIScreen.main.scale,
                                          steps: server.imageVariants)))
```

`URLSession` sam wysyła `Accept-Encoding: gzip, deflate, br` i sam
rozpakowuje (iOS 11+), więc nie trzeba nic zmieniać.

## 5. Desktop (zrobione w Fazie 41)

- `lisek-core`:
  - `ApiClient::image_sized(path, width, etag, last_modified)` raz pyta o
    `/api/client/hello`, zapamiętuje `image_variants` i dopisuje
    `?w=<krok>`;
  - `client::sized_path` to czysta funkcja wyboru kroku;
  - reqwest ma cechy `gzip` i `brotli`.
- `apps/desktop/src/images.rs`:
  - plakaty, miniatury, loga i okładki proszą o kopię w swoim
    zachowywanym rozmiarze (`Shape::copy_width`);
  - tła (do 1920 px) pobierane są w oryginale.

## 6. Cache po stronie klienta

- **ETag:** zachowaj go dla każdego adresu razem z `w`. Kopia ma własny ETag.
  Przy ponownym pytaniu wyślij `If-None-Match`; gdy nic się nie zmieniło,
  dostaniesz `304` bez treści.
- **Avatary:** `avatar_url` ma `?v=` z wersją z serwera. Taki adres można
  trzymać bez pytania (`immutable`, rok).
- **Pozostałe obrazy:** odpowiedź mówi `no-cache`. Wolno je trzymać, ale przed
  użyciem po dłuższym czasie trzeba zrobić rewalidację. Desktop robi ją po
  7 dniach.
- **`Vary: Accept`:** jeśli klient raz wysyła `Accept: image/webp`, a raz nie,
  trzymaj oddzielne wpisy. Najprościej wysyłać zawsze ten sam `Accept`.

## 7. Sprawdzenie

- `curl -H 'Authorization: …' 'https://serwer/api/media/<id>/poster?w=342' -o p.jpg`
  powinien zwrócić plik szeroki na 342 px.
- `curl -H 'Accept-Encoding: gzip' … /api/libraries/<id>/items -D -` powinien
  pokazać `Content-Encoding: gzip`.
- `tools/perf_server.py --base … --username … --password …` mierzy obie rzeczy
  na prawdziwej bibliotece.
