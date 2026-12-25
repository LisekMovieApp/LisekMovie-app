# Powiadomienia na zewnątrz

LisekMovie sam pisze na Discorda, Telegrama, ntfy, Gotify i Slacka albo wysyła JSON na dowolny adres. Bez bota i bez programowania. *A short English version is [at the end](#in-english).*

Administracja → Powiadomienia → „Dodaj cel”. Dla każdego celu wybierasz: o czym pisać, język, biblioteki, limit wieku, na bieżąco czy raz dziennie, wygląd i własną treść. Potem „Wyślij próbną wiadomość”.

Nic nie jest wysyłane, dopóki nie dodasz celu.

## Discord

1. Na Discordzie: ustawienia kanału → Integracje → Webhooki → Nowy webhook → Kopiuj adres.
2. W LisekMovie: Dodaj cel → Discord → wklej adres.

Bot nie jest potrzebny. Adres działa jak hasło: kto go zna, może pisać na Twój kanał. Jeśli wyciekł, usuń webhook na Discordzie i utwórz nowy.

„Karta z polami” pokazuje rok, sezon, ocenę i bibliotekę w osobnych polach, „Zwykły tekst” jeden akapit. Plakat idzie jako plik, więc serwer nie musi być widoczny z internetu. Wzmianki (`@everyone`, role, osoby) są zawsze wyłączone, także gdy ktoś wpisze je w nazwę pliku.

## Telegram

1. Napisz do [@BotFather](https://t.me/BotFather): `/newbot`, podaj nazwę, skopiuj token (`123456789:AA…`).
2. Dodaj bota do grupy albo jako administratora kanału. Do rozmowy prywatnej wystarczy napisać do niego `/start`.
3. Znajdź identyfikator czatu:
   - kanał publiczny: `@nazwa_kanalu`;
   - grupa lub kanał prywatny: napisz coś na czacie, otwórz `https://api.telegram.org/bot<TOKEN>/getUpdates` i odczytaj `chat.id`. Grupy i kanały mają liczbę ujemną, na przykład `-1001234567890`.
4. W LisekMovie: Dodaj cel → Telegram → token i czat.

Grupa z tematami: w polu „Temat grupy” wpisz `message_thread_id` z tej samej odpowiedzi `getUpdates`.

Telegram pozwala botowi na około 20 wiadomości na minutę w jednej grupie, więc LisekMovie zostawia między nimi 3 sekundy, a większą falę nowości składa w jedną listę.

## ntfy i Gotify

- **ntfy:** adres serwera (`https://ntfy.sh` lub własny) i temat. Na publicznym serwerze temat działa jak hasło: kto go zgadnie, czyta wiadomości. Wybierz długi i losowy. Dla własnego serwera z logowaniem podaj też token dostępu. Priorytet 1–5.
- **Gotify:** adres serwera i token aplikacji (Apps → Create Application). Priorytet 0–10.

Serwer w domu ma adres lokalny. Najpierw włącz Ustawienia → „Zezwól na adresy w sieci lokalnej”.

## Slack

W aplikacji Slack: Incoming Webhooks → Add New Webhook to Workspace → skopiuj adres. Dodaj cel → Slack.

## Webhook: wszystko inne

Serwer wysyła `POST` z JSON-em:

```json
{
  "schema_version": 1,
  "id": "0b8f6a52-6f0e-4f0d-9a55-5a1f0c9c7f11",
  "type": "media.added",
  "title": "Nowy film: Lis w mieście (2026)",
  "text": "Nowy film: Lis w mieście (2026)\nMłody lis trafia do wielkiego miasta…",
  "events": [
    {
      "id": "1841", "type": "media.added", "schema_version": 1, "at": "2026-12-24T18:03:40Z",
      "library_id": "a1f2…", "item_id": "77aa…",
      "payload": {"change": "new", "item": {"type": "movie", "title": "Lis w mieście", "year": 2026}}
    }
  ]
}
```

`title` i `text` są gotowe do pokazania, w języku celu. `events` to te same zdarzenia, które daje API (opis pól: [API_BOTY.md](API_BOTY.md)); lista i podsumowanie dnia mają ich więcej niż jedno, a wiadomość próbna ma typ `test` i pustą listę.

| Nagłówek | Znaczenie |
|---|---|
| `X-Lisek-Event` | typ, jak `type` |
| `X-Lisek-Delivery` | numer dostawy, jak `id`; przy ponowieniu ten sam, po nim rozpoznasz powtórkę |
| `X-Lisek-Timestamp` | czas wysłania, sekundy od 1970 r. |
| `X-Lisek-Signature` | `sha256=<hex>`: HMAC-SHA256 z `<timestamp>.<treść>`, kluczem `lsw_…` |

Odpowiedz kodem 2xx w ciągu 20 sekund. Inny kod oznacza ponowienie.

Klucz podpisu pokazuje się raz, po zapisaniu celu. Zgubiony: edytuj cel i zaznacz „Wygeneruj nowy klucz podpisu”.

### Sprawdzanie podpisu

Licz podpis z **surowych bajtów** treści, zanim ktokolwiek sparsuje JSON, porównuj w stałym czasie i odrzucaj wiadomości starsze niż 5 minut.

Python:

<!-- check:python -->
```python
import hashlib, hmac, time

def genuine(key: str, timestamp: str, body: bytes, signature: str) -> bool:
    if not (timestamp or "").isdigit() or abs(time.time() - int(timestamp)) > 300:
        return False
    expected = "sha256=" + hmac.new(key.encode(), timestamp.encode() + b"." + body, hashlib.sha256).hexdigest()
    return hmac.compare_digest(expected, signature or "")
```

Node.js:

<!-- check:node -->
```js
import { createHmac, timingSafeEqual } from 'node:crypto';

export function genuine(key, timestamp, body, signature) {
	if (!/^\d+$/.test(timestamp ?? '') || Math.abs(Date.now() / 1000 - Number(timestamp)) > 300) return false;
	const expected = Buffer.from('sha256=' + createHmac('sha256', key).update(`${timestamp}.`).update(body).digest('hex'));
	const given = Buffer.from(signature ?? '');
	return given.length === expected.length && timingSafeEqual(given, expected);
}
```

W Express użyj `express.raw({ type: 'application/json' })`, żeby `body` było buforem, a nie obiektem.

Rust (`hmac` 0.13, `sha2` 0.11):

<!-- check:rust -->
```rust
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

fn genuine(key: &str, timestamp: &str, body: &[u8], signature: &str, now: i64) -> bool {
    let Ok(at) = timestamp.parse::<i64>() else { return false };
    let Some(hex) = signature.strip_prefix("sha256=").filter(|h| h.len() == 64 && h.is_ascii()) else { return false };
    let bytes: Option<Vec<u8>> = (0..32).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()).collect();
    let Some(bytes) = bytes else { return false };
    let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(key.as_bytes()) else { return false };
    mac.update(timestamp.as_bytes());
    mac.update(b".");
    mac.update(body);
    (now - at).abs() <= 300 && mac.verify_slice(&bytes).is_ok()
}
```

Gotowy odbiorca: [`examples/webhook_receiver.py`](../examples/webhook_receiver.py).

### Własna treść JSON i nagłówki

Niektóre programy chcą własnego kształtu. W „Nagłówki i własna treść” wpisz JSON, w którym `{title}`, `{text}` i `{type}` wewnątrz napisów zostaną podstawione, oraz nagłówki (na przykład `Authorization`). Wartości nagłówków są szyfrowane i nie są już pokazywane.

### Home Assistant

```yaml
automation:
  - alias: "LisekMovie: nowości"
    triggers:
      - trigger: webhook
        webhook_id: lisekmovie-wpisz-tu-dlugi-losowy-ciag
        allowed_methods: [POST]
        local_only: true
    actions:
      - action: notify.mobile_app_telefon
        data:
          title: "{{ trigger.json.title }}"
          message: "{{ trigger.json.text }}"
```

Cel: Webhook, adres `http://<adres-ha>:8123/api/webhook/lisekmovie-wpisz-tu-dlugi-losowy-ciag`. To adres lokalny, więc włącz go w Ustawieniach. Home Assistant nie sprawdza podpisu; chroni go losowy identyfikator i `local_only`.

Do czujników (na przykład „ile plików brakuje”) użyj klucza API i `/api/bot/warnings` w integracji RESTful Sensor.

### n8n

Węzeł **Webhook**, metoda POST, skopiuj „Production URL” do celu. Uwierzytelnianie „Header Auth” z nazwą i wartością, które dodasz też w „Dodatkowe nagłówki” celu, jest prostsze niż podpis. Jeśli chcesz sprawdzać podpis, włącz opcję „Raw Body” i policz go w węźle Code. Dane są w `{{ $json.body.text }}`.

### Matrix

Matrix nie ma własnych webhooków, robi to mostek [matrix-hookshot](https://matrix-org.github.io/matrix-hookshot/latest/setup/webhooks.html): zaproś bota do pokoju, daj mu rolę moderatora, napisz `!hookshot webhook lisekmovie`, a odpowie adresem. Hookshot czyta pole `text`, które nasza wiadomość już ma, więc własna treść nie jest potrzebna.

### WhatsApp

**LisekMovie nie ma wbudowanej obsługi WhatsAppa.** Da się to zrobić przez osobny program, do którego LisekMovie wysyła webhook:

- **Oficjalnie:** WhatsApp Business Platform (Meta) albo pośrednik, zwykle przez n8n lub własny skrypt, bo potrzebne są zatwierdzone szablony wiadomości i konto firmowe. Zwykle jest płatne.
- **Nieoficjalnie:** bramki sterujące WhatsApp Web, na przykład [WAHA](https://github.com/devlikeapro/waha). Ich autorzy ostrzegają, że WhatsApp nie pozwala na boty i nieoficjalnych klientów i że numer może zostać zablokowany. Nie używaj swojego głównego numeru.

WAHA, cel „Webhook”, adres `http://<adres-waha>:3000/api/sendText`, własna treść:

```json
{"session": "default", "chatId": "48123456789@c.us", "text": "{text}"}
```

Klucz bramki dodaj w „Dodatkowe nagłówki” (nazwę podaje jej dokumentacja, zwykle `X-Api-Key`). Nie sprawdzaliśmy tego na prawdziwym koncie.

## Kiedy i ile wiadomości

- Nowości z jednej biblioteki czekają, aż przez 90 sekund nic nowego nie przyjdzie, i do 5 minut na opis i plakat. Odcinki jednego serialu to jedna wiadomość („Nowe odcinki: Ranczo, sezon 4, S04E05-E07”).
- Powyżej 25 tytułów naraz powstaje jedno podsumowanie. Pierwszy skan nowej biblioteki domyślnie nie wysyła nic.
- „Powyżej tylu naraz jedna lista” (cel): gdy czeka więcej wiadomości, zamiast serii idzie jedna lista.
- „Tylko raz dziennie podsumowanie”: wszystko z doby o wybranej godzinie, w strefie czasowej serwera.
- Skan, który nic nie zmienił, nie wysyła wiadomości.

Progi: Administracja → Powiadomienia → Ustawienia.

## Gdy coś nie dochodzi

Każda dostawa jest w „Dzienniku dostaw”: stan, liczba prób, kod odpowiedzi, przycisk „Ponów”.

- Nieudana wiadomość jest ponawiana do 8 razy w ciągu doby, z coraz dłuższą przerwą (30 s, 1 min, 2 min… najwyżej godzina). Gdy usługa poda `Retry-After`, serwer się do tego stosuje.
- Po 10 błędach z rzędu cel jest wstrzymany, a panel główny to pokazuje. Przy `401`, `403`, `404`, `410` od razu, bo to znaczy, że adres lub token już nie działa. Wstrzymany cel jest sprawdzany raz na godzinę; „Wznów” robi to od razu.
- Restart serwera niczego nie gubi ani nie wysyła dwa razy pod innym numerem.

| Objaw | Przyczyna i rada |
|---|---|
| „Adres prowadzi do sieci lokalnej…” | włącz adresy lokalne w Ustawieniach, jeśli to Twoje urządzenie |
| „Adres prowadzi do innego serwera” | zmieniasz adres celu na inny serwer: podaj też ponownie token, temat i wartości nagłówków, żeby stare tam nie trafiły |
| Discord `404` | webhook usunięto na Discordzie: utwórz nowy, wklej adres, „Wznów” |
| Telegram „chat not found” | bot nie jest na czacie albo identyfikator jest bez minusa |
| Telegram „not enough rights” | na kanale bot musi być administratorem |
| Nie ma plakatu | tytuł go nie ma albo cel to ntfy, Gotify lub Slack, które dostają sam tekst |
| Nie ma linku do tytułu | podaj „Publiczny adres serwera” w Ustawieniach i zaznacz „Link do strony tytułu” |
| „Nie da się odczytać zapisanego adresu” | baza została przeniesiona bez `LISEK_SECRET_KEY` z pliku `.env` (zobacz [BACKUP_ODTWARZANIE.md](BACKUP_ODTWARZANIE.md)): podaj adres ponownie |
| Nie przychodzi nic o starych plikach | tak ma być: powiadamiamy o tym, co pojawiło się po dodaniu celu |

## Prywatność i wiek

- Wiadomości nie zawierają adresów IP, tokenów ani ścieżek plików. Ścieżki włączysz osobno dla celu. Nazwa konta pojawia się tylko w wiadomościach o grach, jako nazwa gracza.
- Zgłoszenia problemów nigdy nie zawierają autora, a z opisu usuwane są adresy, e-maile i ścieżki.
- Gracz, który ukrył się w tablicach wyników, to „Ktoś”, a jego osiągnięcia nie są ogłaszane wcale. Gdy statystyki są anonimowe, zamiast nazw są pseudonimy.
- Cel z limitem wieku nie dostaje tytułów powyżej limitu, także w liczbach podsumowania. Dla kanału z dziećmi zaznacz też „ukryj bez kategorii”.
- Wiadomości o serwerze (aktualizacja, dysk, błędy) idą tylko do celów oznaczonych „Kanał administracyjny”.
- Pamiętaj, że wysłana treść jest już u dostawcy: na Discordzie, w Telegramie, na ntfy.sh. LisekMovie nie może jej cofnąć.
- Adresy, tokeny i nagłówki są w bazie zaszyfrowane, a w panelu, logach i błędach zamaskowane.

## In English

Admin → Notifications → "Add a target". Every target has its own events, language, libraries, age limit, timing (live or once a day), look and text. Nothing is sent until you add one. Use "Send a test message" afterwards.

- **Discord:** channel settings → Integrations → Webhooks → New Webhook → Copy URL. No bot is needed. The address works like a password. Mentions are always off. Posters are sent as files, so the server need not be reachable from the internet.
- **Telegram:** talk to [@BotFather](https://t.me/BotFather), `/newbot`, copy the token. Add the bot to the group, or as an administrator of the channel. The chat is `@channel_name` or the number `chat.id` from `https://api.telegram.org/bot<TOKEN>/getUpdates` (negative for groups and channels); a topic is `message_thread_id` from the same answer.
- **ntfy, Gotify:** the server's address and a topic (ntfy) or an application token (Gotify). On a public ntfy server the topic is the password: choose a long random one.
- **Slack:** the address of an Incoming Webhook.
- **Webhook:** a `POST` with JSON, shown [above](#webhook-wszystko-inne), signed in `X-Lisek-Signature` (`sha256=` and the hex HMAC-SHA256 of `<timestamp>.<raw body>` with the key `lsw_…` shown once). The [Python, Node.js and Rust code](#sprawdzanie-podpisu) checks it. `X-Lisek-Delivery` stays the same when a message is sent again. Answer with 2xx within 20 seconds.
- **Own JSON body:** `{title}`, `{text}` and `{type}` are filled in inside its strings; extra headers (such as `Authorization`) are stored encrypted.
- **Home Assistant, n8n, Matrix:** through the webhook, see the examples above. Matrix needs the matrix-hookshot bridge.
- **WhatsApp is not built in.** Use the official WhatsApp Business Platform through n8n or your own script, or an unofficial gateway such as WAHA with an own JSON body. WhatsApp does not allow unofficial clients and may block the number.

A home device has a local address: switch on Settings → "Allow addresses in the local network" first. Failed messages are tried up to 8 times in 24 hours; a target is paused after 10 failures in a row, or at once when its address or token no longer works, and tried once an hour. The delivery log shows every attempt.

Messages contain no IP addresses or file paths (paths can be switched on per target). An account's name appears only in messages about games, as the player. A target with an age limit gets no title above it, in counts either. Players who hide from the leaderboards are "Somebody".
