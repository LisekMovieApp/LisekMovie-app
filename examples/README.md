# Przykłady / Examples

Małe programy, które korzystają z API dla botów. Nie są częścią serwera i nie są z nim instalowane. Licencja: jak cały projekt.

Small programs that use the bot API. They are not part of the server and are not installed with it. Licence: the project's.

| Plik / File | Co robi / What it does | Potrzebuje / Needs |
|---|---|---|
| `lisek_events.py` | czytanie `/api/bot/*` z zapamiętanym kursorem, reszta z tego korzysta / reads `/api/bot/*` and keeps its place; the others use it | Python 3.9+ |
| `telegram_bot.py` | nowości z plakatami na czat Telegrama / new titles with posters to a Telegram chat | Python 3.9+ |
| `discord_bot.py` | nowości na kanał Discorda i polecenie `/recent_titles` / new titles to a Discord channel and a `/recent_titles` command | `pip install -r requirements.txt` |
| `webhook_receiver.py` | odbiera cel „Webhook” i sprawdza podpis HMAC / receives a "Webhook" target and checks the HMAC signature | Python 3.9+ |

Klucz API utworzysz w panelu: Administracja, API, „Nowy klucz”, zestaw „Bot Discord lub Telegram”. Trzymaj go w zmiennej środowiskowej, nie w kodzie. / Make the API key in the panel: Admin, API, "New key", the set "Discord or Telegram bot". Keep it in an environment variable, not in the code.

Bez pisania kodu to samo zrobi panel: Administracja, Powiadomienia. / Without any code the panel does the same: Admin, Notifications.

Opis API / The API: [docs/API_BOTY.md](../docs/API_BOTY.md). Powiadomienia / Notifications: [docs/POWIADOMIENIA_ZEWNETRZNE.md](../docs/POWIADOMIENIA_ZEWNETRZNE.md).
