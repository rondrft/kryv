# Plans

This is a proposal. There is no server, no account and no payment yet, and nothing in Kryv enforces or
checks a plan. [Architecture](architecture.md#phase-4-accounts-and-synchronization) describes the server
that the plans are about.

## The rule

**Everything that runs on the computer of the user is free and has no limits.** That includes the vault,
the command-line tool, the application, backups, history, `kryv leaks` and whatever comes later that
needs no server.

This is a decision about the product, and also the only one that works: the code is open, so anybody can
remove a limit from it, and a limit that only stops honest users is a bad trade. A plan can only limit
what the server does.

Three more rules follow from holding somebody's secrets:

- A plan never blocks reading, exporting or deleting data. Someone who stops paying keeps everything
  that is on the computer and can still download what is on the server.
- Moving to a smaller plan deletes nothing. Projects over the limit stop receiving changes until the user
  chooses which ones to keep.
- No security feature is paid. Encryption, passkeys, the Secret Key, the list of devices and revoking one
  are the same for everybody.

## Proposed split

| | Local | Free account | Paid |
| --- | --- | --- | --- |
| Local vault, projects and history | Unlimited | Unlimited | Unlimited |
| Projects that synchronize | – | 5 | 100 |
| Devices | – | 2 | 10 |
| Previous values on the server | – | 30 days | 1 year |
| Record of access to the account | – | 7 days | 1 year |
| Shared projects | – | – | Later, per member |
| Support | Public issues | Public issues | Email, with a target time |

## Why each limit

What an account costs was estimated from the vault of the performance tests: 200 projects with 5,000
variables. A variable takes about 84 bytes encrypted. With its row, its indexes and three copies for
availability and backups, 1 KiB is a generous figure, so a project of 25 variables takes about 25 KiB and
100 projects less than 3 MiB. **Storage is not a real cost**, and this document does not pretend that it
is. The costs are operating the service, its backups, its security and answering people.

| Limit | Reason | Kind |
| --- | --- | --- |
| Projects | Separates trying it or keeping personal projects from depending on it for work. Five cover the projects that somebody has in hand at one time. | Value |
| Devices | Each one is a key to watch over, a connection that waits for changes and most of the requests. Two cover a desktop and a laptop. | Cost and value |
| Previous values | The only data that grows forever and that backups multiply. Thirty days are enough to undo a mistake; a year is for looking back. | Cost and value |
| Record of access | Grows with every request, and mostly matters to whoever has to account for access. | Cost and value |
| Shared projects | Needs a key for each member, invitations, removing people and support when it goes wrong. It is the most work, and the clearest value for a company. | Cost and value |
| Support | The time of a person, the largest cost of all. | Cost |

100 projects are proposed instead of 30, because going from 30 to 100 costs almost nothing and
someone who pays should not have to choose which projects to leave out. The limit is there to stop the
service from being used as general storage.

Two technical limits are the same for every plan and stop abuse, not use: 64 KiB for each record and a
rate of requests for each device.

### Devices when a computer is lost

A limit of two devices must not get in the way of the main use, which is recovering a computer that was
formatted. Signing in on a new one when there is no room offers to revoke an old one there and then. A
device that has not connected for 90 days does not count.

## Rejected

| Candidate | Why not |
| --- | --- |
| Limiting variables, files or projects in the local vault | Trivial to remove, and it punishes honest users. |
| Paying for security: passkeys, Secret Key, revoking devices | Makes the users who do not pay a weaker target. |
| Paying for `kryv leaks`, comparisons or export formats | They run locally and cost nothing. |
| Slower synchronization in the free plan | Artificial: it costs the same, or more, and looks like a defect. |
| Limiting the size of values by plan | The storage is negligible, and it fails when the user least expects it. |
| Limiting backups or how often they are made | They are local files, and nobody should have a reason not to make one. |
| A badge, themes or icons for those who pay | Filler. |
| Advertising, or selling usage data | Incompatible with a vault. There is no telemetry either. |
| A trial that ends by locking the data | Nobody should fear losing access to their own secrets. |

## In the code

`kryv_core::Entitlements` holds the plan, the limits of projects and devices, and the days of history. Its
default is `Local`, with everything unlimited, and it is what every build uses today.

The synchronization client will fill it with what `GET /v1/account` returns and use it only to explain a
limit before the user reaches it. The server checks every limit by itself, whatever the client says. A
client never works out limits from the name of a plan, so they can change without a new version.

## To decide

- The price, and whether it is per person or per year only.
- Whether people who study or maintain open source projects get the paid plan for free.
- Whether the server will also be open, for those who want to run their own. The limits would then be
  those of the hosted service only.
