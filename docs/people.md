# People, owners and your dashboard

## Owners: you and your teams

Every repository belongs to an **owner**, and the owner is the first part of its address,
like on GitHub:

- **You.** Every account has its own space named after the username, e.g.
  `/arne/forge-notes`. Create repositories there with **New** (sidebar or avatar menu).
- **A team.** Teams own repositories together. Their members have roles (owner, maintainer,
  developer, reporter, guest), and their quests, labels, milestones and bounties are shared.
  Found one under **Teams**. Team names and usernames share one list, so `/guild` is either a
  person or a team, never both.

Clone with the same address: `git clone http://<you>@<host>/<owner>/<repo>.git`, using an
access token as the password.

## Public and private repositories

- **Public**: everyone signed in to this Gamegit can read the code, commits, merge requests
  and leaderboard, and can clone it. Only members can push, open merge requests or comment.
- **Private**: only the owner's members (and site admins) know it exists.

Choose when you create a repository; maintainers change it later under **Repository
settings**.

## Dashboard and profile

The first page after signing in is your dashboard: your repositories and teams, a calendar of
your commits over the last year (each square is a day; darker gold means fewer commits,
brighter more, relative to your own busy days), the repositories you contributed to, and
your recent XP.

Commits count when their **author email** matches your account's email. Private
repositories count in the numbers, but their names are only shown to people who can see them.

Click any name to open that person's **profile**: picture, bio, level, calendar, their
repositories and their place in the guild. Change your name, bio and picture under
**Settings** in the avatar menu; without a picture you get a pixel pattern made from your
username.

## Search

The search box at the top (press `/` to jump there) finds repositories you can see, people,
teams, quests in your teams and merge requests. Use the arrow keys and Enter, or press Enter
right away for the full results page.
