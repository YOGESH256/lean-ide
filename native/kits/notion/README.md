# Notion

The tasks of one Notion database, in a block beside the code editor. Tick one off, look one up,
or click its title to open the page in the browser.

## Setting it up

1. **Make a connection** (Notion's word for a program that may use its API; it used to be
   "integration"). Open <https://app.notion.com/developers/connections>, choose **New
   connection**, give it a name, choose **API token**, and create it. Only an owner of the
   workspace can do this.
2. On its **Configuration** tab, let it **read content** and **update content**. Without the
   second one the list is shown but ticking is refused. Nothing else is needed.
3. **Share the database with it.** In Notion, open the database as a page of its own. In its
   **•••** menu choose **Connections**, then **Add connection**, and pick your connection.
4. **Put the token where the block finds it.** First make the folder, in a terminal:

   ```
   mkdir -p ~/.lean/data/notion
   touch ~/.lean/data/notion/token
   chmod 600 ~/.lean/data/notion/token
   ```

   Then copy the API token from the Configuration tab. On a Mac this puts it into the file
   without showing it anywhere: `pbpaste > ~/.lean/data/notion/token`. Elsewhere, paste it on
   the first line of the file with any text editor.
5. **Say which database.** Copy the link to the database and make the file
   `~/.lean/data/notion/config.json`:

   ```json
   { "database": "https://www.notion.so/your-team/Tasks-0123456789abcdef0123456789abcdef?v=..." }
   ```

   The id alone (the 32 letters and digits before the question mark) is good as well.
6. Put this folder into `~/.lean/kits/`, choose **Notion** in the Kit menu, and allow it. If it
   was open already, press **Look again**.

Instead of the two files, the environment variables `NOTION_TOKEN` and `NOTION_DATABASE` can be
used; they win over the files. On a Mac, a program started from the Dock does not see what is
set in a terminal, so the files are the surer way.

## What it can do

- Shows up to 500 tasks, and says when Notion has more.
- A checkbox when the database has one. Of several, the one called Done (or Complete,
  Completed, Finished) is taken, else the first by the alphabet; the block names it.
- The status (or, without one, a select) and a date under the title.
- Filters by title: type a part of it and press Enter.
- "Look again" reads the settings and the list anew.

## What it cannot do

- Make, rename or delete tasks, or change a status or a date.
- Follow changes by itself: press "Look again".
- Show more than one database, or a second data source of the same database.
- Show a linked view of a database. Share and use the original.

## The token

Whoever has the token can do what the connection may do. The program sends it to Notion with
each request and nowhere else: not to the window, not to its error stream, not to the browser it
starts, and not to an address that Notion's answer points on to.

## The API

Built against version **2026-12-01** of Notion's API (sent as `Notion-Version`), as documented
on 2026-12-26. It needs Python 3.9 or newer and nothing else. `NOTION_API` names another
address for the API, which the tests use for a server on the same machine.
