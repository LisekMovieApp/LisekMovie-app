#!/usr/bin/env python3
"""A Discord bot that announces what is new in LisekMovie and answers `/recent`.

LisekMovie can write to a Discord channel by itself (Admin -> Notifications,
no bot needed); this example is for those who want a bot of their own.

    pip install -r requirements.txt
    export LISEK_URL=http://192.168.1.10:8096 LISEK_KEY=lsk_... \\
           DISCORD_TOKEN=... DISCORD_CHANNEL=123456789012345678
    python3 discord_bot.py

The key needs the scopes `events:read` and `media:recent`.
`--dry-run --once` prints instead of connecting to Discord.
"""
import argparse
import asyncio
import io
import os
import re
import sys

from lisek_events import Lisek, describe

TYPES = "media.added,media.reuploaded"


def plain(text):
    """Titles come from file names and the internet: no markdown, no links with a text."""
    return re.sub(r"([\\*_~`|\[\]<>])", r"\\\1", text)


def recent(lisek, limit=5):
    """The newest titles as lines of text."""
    items = lisek.get("/api/bot/media/recent", limit=limit)["items"]
    return "\n".join("- " + plain(i["title"]) + (f' ({i["year"]})' if i["year"] else "") + (f', {i["episodes_label"]}' if i.get("episodes_label") else "") for i in items) or "Nothing new."


def dry_run(lisek, args):
    for event in lisek.events(args.state, types=TYPES, once=args.once, since_time=args.since):
        headline, text = describe(event)
        print(f"{plain(headline)}\n{plain(text)}", flush=True)
    print(recent(lisek), flush=True)


def run(lisek, args):
    import discord
    from discord import app_commands

    class Bot(discord.Client):
        def __init__(self):
            # Never ping anybody because a title says "@everyone".
            super().__init__(intents=discord.Intents.none(), allowed_mentions=discord.AllowedMentions.none())
            self.tree = app_commands.CommandTree(self)

        async def setup_hook(self):
            await self.tree.sync()
            self.loop.create_task(self.announce())

        async def announce(self):
            await self.wait_until_ready()
            channel = await self.fetch_channel(int(os.environ["DISCORD_CHANNEL"]))
            events = lisek.events(args.state, types=TYPES, since_time=args.since)
            while True:
                # Reading waits for the server: in a thread, so that the bot keeps answering.
                event = await asyncio.to_thread(next, events)
                headline, text = describe(event)
                embed = discord.Embed(title=plain(headline)[:256], description=plain(text)[:2000], color=0xD4AF37)
                poster = event["payload"].get("item", {}).get("poster")
                picture = await asyncio.to_thread(lisek.picture, poster) if poster else None
                if picture:
                    embed.set_thumbnail(url="attachment://poster.jpg")
                    await channel.send(embed=embed, file=discord.File(io.BytesIO(picture), "poster.jpg"))
                else:
                    await channel.send(embed=embed)

    bot = Bot()

    @bot.tree.command(description="The newest titles in LisekMovie")
    async def recent_titles(interaction):
        await interaction.response.defer()
        await interaction.followup.send((await asyncio.to_thread(recent, lisek))[:2000])

    bot.run(os.environ["DISCORD_TOKEN"])


def main():
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("--dry-run", action="store_true", help="print instead of connecting to Discord")
    options.add_argument("--once", action="store_true", help="with --dry-run: stop when nothing is waiting")
    options.add_argument("--state", default="discord_bot.cursor", help="file with the place in the stream")
    options.add_argument("--since", help="on the first run: everything from this moment (2026-12-24T00:00:00Z)")
    args = options.parse_args()
    lisek = Lisek(os.environ["LISEK_URL"], os.environ["LISEK_KEY"])
    (dry_run if args.dry_run else run)(lisek, args)


if __name__ == "__main__":
    try:
        main()
    except KeyError as missing:
        sys.exit(f"set {missing} first (see the beginning of this file)")
    except KeyboardInterrupt:
        pass
