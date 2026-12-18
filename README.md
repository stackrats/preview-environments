# Preview Environments

On-demand copies of a whole multi-site app, such as a Laravel API and a Vue SPA, on a lab server. Each environment gets its own sites, its own branches across the app's repositories, and an instant copy of a cleaned database. Create, reset and delete them from the web screens or the command line.

- [How it works](#how-it-works)
- [Keeping the golden copy fresh](#keeping-the-golden-copy-fresh)
- [Deploying on Laravel Forge](#deploying-on-laravel-forge)
- [Setting up the lab server](#setting-up-the-lab-server)
- [Configuration reference](#configuration-reference)
- [Command line](#command-line)
- [Development](#development)

## How it works

You set up one **template site** on Forge for each part of your app, such as `api.lab.acme.dev` and `suite.lab.acme.dev`, configured the way every environment should be. When someone creates an environment called `demo`:

1. A `lab/demo` branch is made in each repository, from `main` or a branch they pick.
2. A Forge site is made for each part, such as `api-demo.lab.acme.dev`, with the template's settings.
3. The database gets an instant copy-on-write clone of the cleaned golden copy, with its own small database server, or its own file for SQLite.
4. Each site gets the template's `.env` and deploy script, with the hosts, database, Redis databases, app key and your overrides changed for the environment.
5. Each site is deployed, then Horizon and the scheduler are turned on wherever the template site has them.

Resetting puts a fresh copy of the golden database in place. Save points keep the database as it is now, so you can go back to it later. Redeploying applies the templates again, Horizon and the scheduler included.

Deleting stops each site's Horizon and scheduler, then removes the sites, the database and the branches. A branch with commits that aren't merged is kept unless you ask for it to go too. If a site has its own Linux user made for the environment (see `isolated_user`), the user is removed too, unless you untick the box or pass `--keep-users`. A user is always kept, with a note on the environment, if it's a system user, PHP still has a pool for it, something is still running as it, its home folder still has files in it, or another site uses it.

Each step is a durable workflow, so a deploy or a restart part way through picks up where it stopped. The template sites are never changed.

The database can be MariaDB 10.5 or newer, MySQL 8.0 or newer, PostgreSQL 13 or newer, or SQLite. Use the same one as production, at the same major version.

## Keeping the golden copy fresh

Every environment's database is copied from the golden copy. To keep it close to production, give the server a `[servers.<name>.database.refresh]` section. At the time you set, and whenever someone presses **Refresh now** on the Lab servers screen or runs `preview:refresh`:

1. Your `backup` command prints the newest production backup as SQL.
2. The backup is loaded into the **cleaning room**: a separate, private database that the sites can't reach.
3. Every table is checked against your `[cleaning.tables]` rules, then cleaned.
4. Only the cleaned data is copied into the golden copy, which is saved as a new version. New environments and resets use it from then on. Environments you already have keep their copy until they're reset.
5. The cleaning room is shut down and its files deleted.

If anything goes wrong, the cleaning room is still shut down and the golden copy goes back to its last saved version, so environments never get a half-loaded copy.

### Where the cleaning happens

| Setting | Where |
| --- | --- |
| Nothing extra | On the lab server, in the cleaning room. The simplest setup |
| `clean_on = "preview@cleaner.acme.dev"` | On another server, over SSH. The backup is fetched and cleaned there, so the lab server only ever receives cleaned data |
| `already_clean = true` | Nowhere: your backup is already cleaned, and it's loaded into the golden copy as it is |

The cleaning room has no network port. Its socket is in a folder only the app's own Linux group can open, and its only account is the app's user, so the sites, which run as other users, can't connect to it. For SQLite, the cleaning room is a folder only the app's user can open. This depends on the app running as its own Linux user, apart from the sites, as in the Forge setup below. The raw copy only exists while a refresh runs. Its files are deleted afterwards but not wiped securely, so keep the disk encrypted if that matters to you.

### Cleaning rules

Every table in the backup must be listed under `[cleaning.tables]`, either kept, emptied or with rules for its columns, or the refresh stops and lists what's missing. Laravel's own tables, such as `migrations`, `sessions`, `jobs` and `cache`, have sensible defaults. Any column whose name looks personal, such as `email`, `phone`, `first_name`, `address`, `date_of_birth` or `remember_token`, needs a rule too, even in a table you keep. If a table has a trigger, the refresh stops, because a trigger could copy personal data somewhere else while it's cleaned. On PostgreSQL, rules count as triggers, and ordinary triggers are fine because they're switched off while cleaning.

These checks go by names, so they can't see personal data in a column with an ordinary name, such as a JSON `meta` column. Read through each table you keep. See [`[cleaning.tables]`](#cleaningtables) for the rules.

## Deploying on Laravel Forge

The app runs on the lab server itself, because it manages the database copies there.

### DNS

Point a wildcard record, such as `*.lab.acme.dev`, at the lab server so every environment's sites resolve.

### Rust

Over SSH as the site's user (`preview` below), beside Forge's Node:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
```

### Site

New site → **Other**, domain such as `preview.lab.acme.dev`, repository `stackrats/preview-environments`, branch `main`. Advanced settings: web directory `/public`, zero downtime deployments on, user isolation on with the user `preview`.

Create a database and user for the app on the server's database in Forge. The environment below is for MariaDB. For MySQL, use `mysql` and `mysql://`; for PostgreSQL, `postgres` and `postgres://...:5432/preview`.

### Environment

```ini
APP_NAME="Preview Environments"
APP_ENV=production
APP_DEBUG=false
APP_KEY=base64:...                  # openssl rand -base64 32
APP_URL=https://preview.lab.acme.dev
LOG_CHANNEL=stderr

DB_CONNECTION=mariadb
DATABASE_URL=mariadb://preview:password@127.0.0.1:3306/preview

SESSION_DRIVER=database
CACHE_STORE=database
QUEUE_CONNECTION=database
WORKFLOW_STORE=database

PREVIEW_CONFIG=/home/preview/preview.lab.acme.dev/preview-environments.toml
ALLOWED_GITHUB_USERS=octocat,hubot
GITHUB_CLIENT_ID=
GITHUB_CLIENT_SECRET=
FORGE_TOKEN=
GITHUB_TOKEN=
```

Copy [`preview-environments.example.toml`](preview-environments.example.toml) to the `PREVIEW_CONFIG` path and fill it in. It lives outside the releases, so editing it needs no rebuild: restart the app's background processes afterwards.

### Deploy script

```sh
set -e

$CREATE_RELEASE()

cd $FORGE_RELEASE_DIRECTORY

export CARGO_TARGET_DIR=$FORGE_SITE_ROOT/target
export CARGO_BUILD_JOBS=1
$HOME/.cargo/bin/rustup toolchain install
$HOME/.cargo/bin/cargo build --release --locked
mkdir -p bin && cp $CARGO_TARGET_DIR/release/preview-environments bin/
npm ci
npm run build

if [ -f "$FORGE_SITE_ROOT/preview-environments.toml" ]; then
    ./bin/preview-environments preview:check --offline
fi
./bin/preview-environments migrate --force

$ACTIVATE_RELEASE()

pkill -TERM -f "$FORGE_SITE_ROOT/current/bin/preview-environments" || true
```

Once the config file is in place, `preview:check --offline` stops the deploy if it has problems. Until then the app deploys anyway, so you can sign in and see what's missing. The last line restarts the app and its queue worker on the new build. It uses `-f` because Linux shortens process names to 15 characters.

### Nginx

In the site's configuration, replace `location / { ... }` with:

```nginx
location / {
    try_files $uri @app;
}

location @app {
    proxy_pass http://127.0.0.1:8000;
    proxy_http_version 1.1;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header Connection "";
    proxy_read_timeout 60s;
}
```

### Background processes

| Name | Command | Graceful shutdown |
| --- | --- | --- |
| `preview-environments` | `/home/preview/preview.lab.acme.dev/current/bin/preview-environments` | 25 seconds |
| `preview-environments-queue` | `/home/preview/preview.lab.acme.dev/current/bin/preview-environments queue:work` | 1200 seconds |
| `preview-environments-refreshes` | `/home/preview/preview.lab.acme.dev/current/bin/preview-environments queue:work --queue=refreshes` | as long as Forge allows |

All three run as `preview`, with the working directory `/home/preview/preview.lab.acme.dev/current` and 1 process. The queue worker runs the environment workflows. Its long shutdown lets a database copy finish before it stops. The refreshes worker loads and cleans backups, which can take hours, so it has its own worker and never holds up environments. A deploy lets a running refresh finish before the worker restarts. If the worker is stopped part way through, the refresh starts again from the beginning.

### Scheduler

Add a scheduled job in Forge that runs every minute as `preview`:

```sh
cd /home/preview/preview.lab.acme.dev/current && ./bin/preview-environments schedule:run
```

It starts the nightly golden copy refresh, recovers stalled workflows, clears out old workflow records and removes golden copies no environment uses.

### Signing in

Create a GitHub OAuth app with the callback URL `https://preview.lab.acme.dev/auth/github/callback` and put its ID and secret in `GITHUB_CLIENT_ID` and `GITHUB_CLIENT_SECRET`. Only the GitHub usernames in `ALLOWED_GITHUB_USERS` can sign in. To take someone off, change the list and restart the app's background processes. They lose access on their next click.

### Tokens

- `FORGE_TOKEN`: a Forge API token from someone in the organization who can manage the lab server. Forge must have GitHub connected as a source control provider. Give it these scopes:
  - `server:view`, `site:meta`, `site:create`, `site:delete`, `site:manage-deploys`, `site:manage-environment` and `site:manage-ssl` for the sites
  - `server:create-databases` and `server:delete-databases` for the `empty` database driver
  - `server:create-daemons`, `server:delete-daemons`, `server:create-schedulers` and `server:delete-schedulers` for Horizon and the scheduler
  - `recipe:manage` and `recipe:view` to remove the Linux users made for environments. Forge has no other way to remove a user, so the app runs a short recipe as root on the lab server and deletes it afterwards. Recipes can run on any server in the organization, so leave these two out if you'd rather not allow that: the users are then kept, and the environment says so.
- `GITHUB_TOKEN`: a fine-grained personal access token for the app's repositories with **Contents: read and write** and **Metadata: read**. It creates, compares and deletes branches.

Use tokens that belong to the lab, not production.

## Setting up the lab server

The `zfs` database driver gives every environment a ZFS clone of a cleaned golden copy, served by its own small MariaDB, MySQL or PostgreSQL server that listens only on a socket. With SQLite there's no server: each copy is a folder holding the database file. Clones take seconds and use space only for what changes. The files are in [`deploy/lab-server`](deploy/lab-server).

> Only cleaned data ever reaches the golden copy and the environments. A raw backup is only ever loaded into the private cleaning room, which is shut down and deleted once the refresh is over. See [Keeping the golden copy fresh](#keeping-the-golden-copy-fresh).

### 1. ZFS

```sh
sudo apt install zfsutils-linux
sudo zpool create -O compression=lz4 -O atime=off -O recordsize=16k lab /dev/disk/by-id/...   # a spare disk or partition; recordsize=8k for PostgreSQL
sudo zfs create -o mountpoint=/var/lib/preview-environments/_golden lab/golden
sudo zfs create -o mountpoint=none lab/environments
sudo chown mysql:mysql /var/lib/preview-environments/_golden         # MariaDB or MySQL
sudo chown postgres:postgres /var/lib/preview-environments/_golden   # PostgreSQL; leave it as root's for SQLite
```

The database server is already installed by Forge, as whichever one you picked for the server. The copies run as separate small servers, apart from Forge's own. For SQLite, install its command line tool and the tools the helper uses to share and release the files instead:

```sh
sudo apt install sqlite3 acl psmisc
```

### 2. The helpers, units and settings

Each engine has its own settings and units:

| Engine | Settings | Units |
| --- | --- | --- |
| MariaDB | `mariadb.cnf` | `preview-mariadb@.service`, `preview-cleaning-mariadb.service` |
| MySQL | `mysql.cnf` | `preview-mysql@.service`, `preview-cleaning-mysql.service` |
| PostgreSQL | `postgresql.conf`, `pg_hba.conf` | `preview-postgresql@.service`, `preview-cleaning-postgresql.service` |
| SQLite | none | none |

For MariaDB:

```sh
sudo install -m 0755 -o root -g root preview-environments-zfs preview-environments-cleaning /usr/local/sbin/
sudo install -d /etc/preview-environments
sudo install -m 0644 -o root -g root zfs.conf.example /etc/preview-environments/zfs.conf
sudo install -m 0644 -o root -g root mariadb.cnf /etc/preview-environments/
sudo install -m 0644 -o root -g root preview-mariadb@.service preview-cleaning-mariadb.service /etc/systemd/system/
sudo systemctl daemon-reload
```

For MySQL or PostgreSQL, install that engine's files from the table instead. For SQLite, install just the two helpers and `zfs.conf`. Then:

- Set `ENGINE` in `/etc/preview-environments/zfs.conf` to the same engine as the app's config, and change the dataset names there if yours differ.
- For PostgreSQL, change `17` in both units to the version the server has (`ls /usr/lib/postgresql`), then run `sudo systemctl daemon-reload` again.
- If AppArmor confines MySQL's `mysqld`, as Ubuntu's packages do, let it use the copies' folders:

  ```sh
  sudo tee -a /etc/apparmor.d/local/usr.sbin.mysqld <<'EOF'
  /etc/preview-environments/mysql.cnf r,
  /var/lib/preview-environments/ r,
  /var/lib/preview-environments/** rwk,
  /var/lib/preview-environments-cleaning/ r,
  /var/lib/preview-environments-cleaning/** rwk,
  /run/preview-environments/** rwk,
  /run/preview-environments-cleaning/** rwk,
  EOF
  sudo apparmor_parser -r /etc/apparmor.d/usr.sbin.mysqld
  ```

  Do the same for MariaDB's `mariadbd` if your system confines it.

The settings file holds what every copy shares, such as its memory. The cleaning room uses it too. Skip `preview-environments-cleaning` and its unit if you clean on another server or your backups are already clean.

The cleaning room keeps its files in `/var/lib/preview-environments-cleaning` while a refresh runs, so that disk needs room for a full copy of production.

### 3. Sudo

The app runs the helpers through `sudo`, which may only run the helpers. The helpers check every name they're given.

```sh
sudo visudo -cf sudoers
sudo install -m 0440 -o root -g root sudoers /etc/sudoers.d/preview-environments
```

Change `preview` in the file first if the app runs as another user.

### 4. The golden copy

The golden copy is a data folder of cleaned data in `lab/golden`. Each snapshot is a version; new environments use the newest. Make the data folder once, for your engine:

```sh
# MariaDB. Its root@localhost account signs in with unix_socket, which is MariaDB's default.
sudo -u mysql mariadb-install-db --datadir=/var/lib/preview-environments/_golden

# MySQL. Its root account starts without a password; the helper switches it to auth_socket
# the first time it starts the copy, so only Linux's root can sign in as it.
sudo mysqld --defaults-file=/etc/preview-environments/mysql.cnf --initialize-insecure --user=mysql \
  --datadir=/var/lib/preview-environments/_golden

# SQLite needs nothing here: the first refresh makes <database>.sqlite in the folder.

# PostgreSQL, with your version in place of 17.
sudo -u postgres /usr/lib/postgresql/17/bin/initdb --pgdata=/var/lib/preview-environments/_golden \
  --encoding=UTF8 --locale=C.UTF-8 --auth-local=peer --auth-host=reject
```

Then fill it with the first refresh, once the app is set up:

```sh
cd /home/preview/preview.lab.acme.dev/current && ./bin/preview-environments preview:refresh --wait
```

The `backup` command runs as the app's user with the app's environment, so give that user whatever it needs to fetch the backup, such as cloud storage credentials. It must print plain SQL for one database:

- MariaDB or MySQL: a `mariadb-dump` or `mysqldump` file, without `CREATE DATABASE` or `USE`.
- PostgreSQL: a plain `pg_dump` made with `--no-owner --no-privileges`, because the copies don't have production's roles. For a custom-format dump, print it with `pg_restore --no-owner --no-privileges -f - latest.dump`.
- SQLite: what `sqlite3 latest.sqlite .dump` prints. Fetch the file first if it's stored elsewhere, such as `aws s3 cp s3://acme-backups/latest.sqlite /tmp/latest.sqlite && sqlite3 /tmp/latest.sqlite .dump`.

Each site's Linux user signs in to its copy through the socket, with no password, as a database account of the same name. On PostgreSQL every site's role acts as `preview_owner`, which owns everything in the copy, so migrations can change any table.

On SQLite, each copy's folder and file are shared with its sites' Linux users through file permissions, and nobody else can open them. As there's no server to stop, resetting, going back to a save point or deleting first stops whatever still has that environment's file open, such as its queue workers. Horizon and Forge's daemons start them again.

### 5. Check

```sh
sudo -u preview sudo -n /usr/local/sbin/preview-environments-zfs check mariadb
sudo -u preview sudo -n /usr/local/sbin/preview-environments-cleaning check mariadb
cd /home/preview/preview.lab.acme.dev/current && ./bin/preview-environments preview:check
```

Use `mysql`, `postgresql` or `sqlite` in place of `mariadb` for those engines.

### Cleaning on another server

To keep raw backups off the lab server entirely, clean them on another server and set `clean_on`. On that server:

1. Install the server package for your engine, at production's major version. Its own service can stay off. For SQLite, install `sqlite3`.
2. Make a user for the lab server to sign in as, such as `preview`, and add the lab app user's SSH public key to its `authorized_keys`.
3. Install `preview-environments-cleaning`, and your engine's settings and `preview-cleaning-...` unit, as in step 2 above, and the sudoers file with only its second line, naming that user.
4. Give that user what it needs to fetch the backup. The `backup` command runs there.

Then, on the lab server, accept the cleaning server's host key once as the app user:

```sh
sudo -u preview ssh preview@cleaner.acme.dev sudo -n /usr/local/sbin/preview-environments-cleaning check mariadb
```

### What the helper does

| Action | What happens |
| --- | --- |
| `check <engine>` | Checks ZFS, the datasets, the database server and its unit are in place, and that `zfs.conf` names the same engine as the app |
| `create <env> <db> <users>` | Clones the newest golden snapshot to `lab/environments/<env>`, starts `preview-<engine>@<env>` and lets each site user sign in to `<db>` through the socket. For SQLite, shares the copy's file with each site user instead |
| `reset <env> <db> <users>` | Throws the copy away and clones it again |
| `save <env> <point>` | Snapshots the copy |
| `restore <env> <point>` | Rolls the copy back to the snapshot, dropping later ones |
| `forget <env> <point>` | Removes a snapshot |
| `destroy <env>` | Stops the database and removes the copy |
| `prune` | Removes golden snapshots that no environment uses, apart from the newest |
| `golden-open <db>` | Starts the golden copy's database server and lets the app load a new `<db>` into it |
| `golden-close <db>` | Stops it and snapshots it as the newest version, if `<db>` has tables |
| `golden-abort` | Stops it and puts back the newest saved version |

And `preview-environments-cleaning`:

| Action | What happens |
| --- | --- |
| `check <engine>` | Checks the engine's server, its cleaning unit and its settings are in place |
| `open <engine> <db>` | Throws away any earlier cleaning room, makes a fresh one with an empty `<db>` and lets only the calling user sign in |
| `close` | Stops the cleaning room and deletes its files |

## Configuration reference

### `.env`

| Variable | What it's for |
| --- | --- |
| `PREVIEW_CONFIG` | The config file, relative to the app's folder or a full path. Defaults to `preview-environments.toml` |
| `ALLOWED_GITHUB_USERS` | GitHub usernames allowed to sign in, separated by commas |
| `GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET` | The GitHub OAuth app people sign in with |
| `FORGE_TOKEN`, `GITHUB_TOKEN` | Tokens the config file reads with `${...}` |

The rest are the usual Laravel for Rust settings, as in the Forge environment above.

### The config file

[`preview-environments.example.toml`](preview-environments.example.toml) is a complete example. `${NAME}` anywhere in the file reads `NAME` from `.env`. If the file has a problem, the app still starts, the screens list what's wrong, `preview:check` fails and nothing can be created until it's fixed.

#### Top level

| Key | Default | What it's for |
| --- | --- | --- |
| `branch` | `preview/{name}` | The branch made in every repository. Must include `{name}` |
| `default_server` | the first server | The server new environments go on |

#### `[servers.<name>]`

| Key | Default | What it's for |
| --- | --- | --- |
| `provider` | | `forge` |
| `domain` | | Sites are made under this domain |
| `user` | `forge` | The Linux user new sites share |
| `max_environments` | `4` | How many environments the server holds |
| `lets_encrypt` | `true` | Ask for a certificate for every new site |
| `redis` | | `{ first, last, variables }`: each environment gets one Redis database number per variable, from the range `first` to `last`. Needed when a site uses Redis |
| `templates` | | The template site's ID for each site key |
| `database` | | See below |

Forge settings, in the same table:

| Key | Default | What it's for |
| --- | --- | --- |
| `token` | | A Forge API token, such as `"${FORGE_TOKEN}"` |
| `organization` | | The organization's slug from its Forge URL |
| `server` | | The server's Forge ID |
| `domain_mode` | `custom` | `custom` for your own domain, `on-forge` for Forge's |
| `api_url` | `https://forge.laravel.com/api` | |

#### `[servers.<name>.database]`

| Key | Default | What it's for |
| --- | --- | --- |
| `driver` | | `zfs` for a clone of the golden copy, `empty` for an empty database on the server's own database server |
| `engine` | `mariadb` | `mariadb`, `mysql`, `postgresql` or `sqlite`: whichever production uses. With `zfs`, `ENGINE` in the lab server's `zfs.conf` must match |

For `zfs`:

| Key | Default | What it's for |
| --- | --- | --- |
| `database` | | The database name inside the golden copy. For SQLite, the file is `<database>.sqlite` |
| `helper` | `/usr/local/sbin/preview-environments-zfs` | |
| `socket` | `/run/preview-environments/{name}/mysqld.sock`, `/run/preview-environments/{name}` for PostgreSQL, `/var/lib/preview-environments/{name}` for SQLite | Each copy's socket. For PostgreSQL, the folder it's in; for SQLite, the folder holding the file |
| `refresh` | | See below |

For `empty`, `host` (default `127.0.0.1`) and `port` (default `3306`, or `5432` for PostgreSQL) say where sites reach the server's database. SQLite can't use `empty`, as there's no server to make databases on. Save points and resets need `zfs`.

#### `[servers.<name>.database.refresh]`

How the golden copy is kept fresh. Needs the `zfs` driver.

| Key | Default | What it's for |
| --- | --- | --- |
| `backup` | | A shell command that prints the newest production backup as SQL, such as `"aws s3 cp s3://acme-backups/latest.sql.gz - \| gunzip"`. See [the golden copy](#4-the-golden-copy) for what it should hold |
| `at` | | The time to refresh every night, such as `"03:00"`. Leave it out to refresh only when someone asks |
| `timezone` | `UTC` | The time zone for `at`, such as `"Pacific/Auckland"` |
| `clean_on` | | Clean on another server over SSH, such as `"preview@cleaner.acme.dev"` |
| `already_clean` | `false` | The backup is already cleaned: load it as it is, with no cleaning room |
| `cleaning_helper` | `/usr/local/sbin/preview-environments-cleaning` | |
| `cleaning_socket` | `/run/preview-environments-cleaning/mysqld.sock`, `/run/preview-environments-cleaning` for PostgreSQL, `/var/lib/preview-environments-cleaning` for SQLite | |

#### `[cleaning.tables]`

How each table is cleaned. Every table in the backup must be listed, apart from Laravel's own tables, which have defaults: `migrations` is kept, and `cache`, `cache_locks`, `failed_jobs`, `job_batches`, `jobs`, `password_reset_tokens`, `password_resets`, `personal_access_tokens`, `sessions` and the Pulse and Telescope tables are emptied. List one of them to change that. On PostgreSQL, write a table outside the `public` schema with its schema, such as `"audit.logs" = "empty"`.

```toml
[cleaning.tables]
countries = { name = "keep" }   # keep the table, including a column that looks personal
audit_logs = "empty"            # remove every row
products = "keep"               # keep the table as it is

[cleaning.tables.users]         # change some columns and keep the rest
name = "name"
email = "email"
password = "password"
remember_token = "null"
```

| Column rule | Becomes |
| --- | --- |
| `"keep"` | Left as it is |
| `"null"` | `NULL` |
| `"empty"` | An empty text |
| `"name"` | `Person 12` |
| `"email"` | `person-12@example.test` |
| `"phone"` | `000 0000012` |
| `"address"` | `12 Example Street` |
| `"password"` | The hash of `password`, so everyone signs in with that |
| `{ value = "..." }` | The same text for every row |
| `{ sql = "..." }` | Any SQL expression, such as `"LEFT(notes, 0)"` |

`name`, `email`, `phone` and `address` use the row's `id`, so they're different for every row and the table needs an `id` column. A column that's `NULL` stays `NULL`. Emptying a table that others point at leaves those links pointing at nothing. PostgreSQL won't copy rows like that, so there the refresh stops and names them: empty the table that points too, or set its linking columns to `"null"`.

#### `[source_control.<name>]`

| Key | Default | What it's for |
| --- | --- | --- |
| `provider` | | `github` |
| `token` | | A GitHub token, such as `"${GITHUB_TOKEN}"` |
| `api_url` | `https://api.github.com` | For GitHub Enterprise Server |
| `web_url` | `https://github.com` | For links to branches |

#### `[sites.<key>]`

The key, such as `api`, names the site everywhere else. Use lowercase letters, numbers and underscores.

| Key | Default | What it's for |
| --- | --- | --- |
| `repository` | | Such as `acme/api` |
| `source_control` | the first account | Which `[source_control.<name>]` the repository is on |
| `from` | `main` | The branch new branches are made from. People can pick another when they create an environment |
| `subdomain` | | Such as `api-{name}`. Must include `{name}` |
| `database` | `false` | The site uses the environment's database. Its `DB_*` settings are filled in |
| `redis` | `false` | The site uses the environment's Redis databases |
| `isolated_user` | | Give the site its own Linux user, such as `api-{name}`, instead of the server's shared one. A user named after the environment is removed when the environment is deleted |
| `lets_encrypt` | the server's | Ask for a certificate for this site |
| `horizon` | the template's | Turn Horizon on or off for this site, whatever the template site does |
| `scheduler` | the template's | Turn the Laravel scheduler on or off for this site, whatever the template site does |
| `env` | | `.env` values to set, with placeholders |

#### Placeholders

| Placeholder | Becomes |
| --- | --- |
| `{name}` | The environment's name, such as `demo` |
| `{site}` | The site's key, such as `api` |
| `{server.domain}` | The server's domain |
| `{sites.<key>.domain}` | Another site's domain, such as `api-demo.lab.acme.dev` |
| `{sites.<key>.url}` | Another site's URL, such as `https://api-demo.lab.acme.dev` |

#### What each site's `.env` gets

Starting from the template site's `.env`:

- Every template site's host becomes the environment's host for that site, in both the `.env` and the deploy script.
- `APP_URL` becomes the site's URL and `APP_KEY` a new key, kept from then on, if the template has them.
- Database sites get `DB_HOST`, `DB_PORT`, `DB_DATABASE`, `DB_USERNAME` and `DB_PASSWORD`, and `DB_SOCKET` on MariaDB and MySQL. On PostgreSQL, `DB_HOST` is the socket's folder, which Laravel's `pgsql` connection understands. SQLite sites get only `DB_DATABASE`, the full path of their copy's file.
- Redis sites get their own number for each Redis variable.
- Your `env` values are applied last, and `PREVIEW_ENVIRONMENT` is set to the environment's name.

## Command line

| Command | What it does |
| --- | --- |
| `preview:list [--all]` | Lists environments, with deleted ones if you add `--all` |
| `preview:create <name> [--server=lab] [--from=api=feature/x] [--wait]` | Creates an environment |
| `preview:reset <name> [--wait]` | Puts a fresh copy of the database in place |
| `preview:redeploy <name> [--wait]` | Applies the templates again and deploys every site |
| `preview:save <name> [--label="Before the import"] [--wait]` | Makes a save point |
| `preview:restore <name> [save point] [--wait]` | Goes back to a save point, or lists them |
| `preview:delete <name> [--with-branches] [--keep-users] [--wait]` | Deletes an environment |
| `preview:refresh [server] [--wait]` | Loads a fresh, cleaned copy of production into the golden copy |
| `preview:prune` | Removes golden copies no environment uses |
| `preview:check [--offline]` | Checks the config file and, unless `--offline`, that every provider can be reached |

## Development

```sh
cp .env.example .env
cargo run -- key:generate
npm install
cargo run -- migrate
npm run dev        # the app, a queue worker and Vite, rebuilt as you edit
cargo test
```

Tests never call Forge, GitHub, ZFS or a database server: they use the framework's HTTP and process fakes, with an in-memory Forge and GitHub in [`tests/support`](tests/support/mod.rs).

## License

MIT. See [LICENSE.md](LICENSE.md).
