# Search and collapse themes: design

Date: 2026-12-31. Project: lil-rusty-screen (`lrs-editor` only). Issue: #40, a part of #73.

Items marked **(call)** were decided by the author of this document, not by the owner, and are open
to correction.

## Why

The page *Themes* shows every theme of every added repository, one repository below another. With many of
them the page gets long, and there is no way to reach one theme except scrolling.

## Goals

- Collapse the user's own themes and each repository, also after a restart of the editor.
- Find a theme by typing, in everything that is on the page.
- Notice a new version of an added theme while its repository is collapsed.

## Non-goals

- Finding new repositories on GitHub, or any new request to it.
- Remembering the text of the search: after a restart, themes would seem to be gone **(call)**.
- Sorting, tags, other sizes of cards (#42).

## Approaches

1. **Keep the two views and share what is common. Chosen by the owner.** `ThemesPage` owns the search field
   and passes the text to `GalleryView`. The heading with its arrow and the matching are shared. Little
   changes, but the page has to ask the gallery whether anything was found there.
2. **One list, with the user's themes as one more shelf.** Search and collapsing are written once, but about
   1000 lines of working code change, and the two kinds of cards still have different buttons.

## In the window

```text
[+ New theme]   [ Search themes            x ]

v My themes  5
  [card] [card] [card]

More themes  [Refresh]
[ owner/name ...        ] [Add repository]
v LilConsul/lil-rusty-screen  3
  [card] [card] [card]
> someone/themes  12   1 new version       x
```

### Collapsing

- The arrow in a heading hides and shows its cards. The name of a repository stays a link to GitHub.
- A heading shows the number of its themes, once it is known.
- It also shows how many themes have a new version, open or collapsed **(call)**. This needs only the list from
  GitHub and the installed themes, so it is there before the pictures.
- Themes of a collapsed repository are still downloaded, because the search needs their names.
- A repository that is loading or failed can be collapsed too.

### Search

- The field filters while the user types. Escape and a button in the field clear it.
- As in the list of sensors, every word must be somewhere, in any order, and case does not matter.
- It looks at the name, folder, description and author of a theme, and at the name of its repository. The
  folder is there because it is all that is known until a theme is downloaded **(call)**.
- Whatever has matches is shown open, and its heading counts the matches. Whatever has none is hidden, also a
  repository that failed. The arrows do nothing meanwhile **(call)**, so clearing the field brings back
  the page as it was.
- A theme that is downloaded during a search appears as soon as it matches.
- With no matches, one line says that nothing was found. While themes are still loading, it says that instead.
- *New theme*, *Refresh* and the field for repositories stay in sight **(call)**.
- Leaving the page keeps the text until the editor is closed **(call)**.

## Settings

`editor.collapsed` in `config.toml` is a list of `owner/name`, and `mine` for the user's own themes; no
repository can have that name, because it has no slash. Repositories are compared without case.

- Nothing collapsed removes the key. Entries that name nothing known are ignored.
- Removing a repository removes its entry too, so it is open if it is added again **(call)**.
- The settings are the only place for this state. If the file cannot be written, a notice says why, as for
  `editor.repositories`, and nothing collapses.
- The monitor does not check `editor`, so it does not warn about the key.

## Tests

With the made-up GitHub of the existing tests, so they need no network:

- Collapsing hides the cards, survives *Refresh* and a new start, and is undone by a second click.
- A collapsed repository shows its new versions.
- The search finds by name, description, author and repository, in several words and any case, and also in what
  is collapsed; clearing it brings back what was collapsed.
- It sends no requests.
- Nothing found, and still loading.
- Unknown and broken values of `editor.collapsed`, and the entry of a removed repository.

The new texts are in `locales/en.yml`.

## Left to the builder

Names, the place of the shared code and the exact distances, within `src/ui/style.rs`.
