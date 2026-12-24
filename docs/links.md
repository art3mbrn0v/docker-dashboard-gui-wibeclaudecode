# Links between containers

How the program understands which containers work together, and how it helps to connect
them. Code: `src/links/` (model, picture), `src/builder/connect.rs` (changes in a compose
file), `src/builder/stacks/` (ready-made files), `src/builder/known.rs` (common images).

## What a link is

One container *uses* another one if at least one of these is true:

- it starts after it (`depends_on`);
- one of its variables holds the other's address: `DB_HOST=db`, `CACHE=cache:6379`,
  `DATABASE_URL=postgres://app@db/app`.

Being in one network is not a link. It only makes one possible, and in a network with ten
containers it says nothing about who uses whom.

A link carries what is needed to judge it: common networks, what the user waits for
(`started`, `healthy`, `completed`), the variables with the address, common volumes.

## One model, two sources

```text
compose file ──► builder/connect.rs ──┐
                                      ├──► Vec<Member> ──► links() ──► problems()
docker inspect ► links/running.rs ────┘                       └──────► picture and words
```

`Member` is a service of a file or an existing container. Everything after it is the same
for both, so the map in the Builder and the map in the section Networks cannot disagree.
For containers the names of the compose file are used (`db`, not `demo-db-1`), and the
project name is cut from the networks (`back`, not `demo_back`).

## What connecting does

The switch "Uses db" makes three changes in the text, each only if it is still missing:

1. **Network.** Without a common one the user joins the first network of the other service.
   A service without a list was in `default`; the list keeps `default`, or the service would
   lose its other neighbours.
2. **Order.** `depends_on`, with `condition: service_healthy` if the other one has a health
   check: "started" says nothing about being ready to answer.
3. **Address.** Only for images where the variable is known, such as `WORDPRESS_DB_HOST`.
   For all others the row shows the address to use, for example `db:3306`.

Switching off removes the order and the variables. Networks stay, because something else may
need them. As everywhere in the Builder, comments and the rest of the text do not change, and
a change that cannot be made safely is refused.

## What counts as a problem

- no common network: the link cannot work;
- waiting for "healthy" without a health check in the file;
- an address without an order of the start;
- an order without waiting, although there is a health check;
- `localhost` as an address: inside a container this is the container itself.

## Rules of the ready-made stacks

- The database is only in the network `back`, which is `internal`: it cannot be reached from
  outside and cannot reach the internet. What people open is in `front` as well.
- Ports are open for this machine only (`127.0.0.1`).
- Databases have a health check, and the others wait for it. Everything has a memory limit.
- No password stands in the file. `${DB_PASSWORD:?}` makes Compose refuse to start without
  one. When the file is saved, the Builder offers to write random ones to `.env`, readable
  only by the owner. Nothing that exists is replaced.
