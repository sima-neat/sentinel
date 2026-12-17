# Working on Sentinel

## Keep the API backward compatible

Insight, agents and customer tools read Sentinel through the `/v1` API, its
metric keys, and the cache and run files the daemon writes. A change that
breaks them breaks those clients in the field. The policy is in
[`contract/README.md`](contract/README.md).

Do not:

- remove or rename an endpoint, a response field or a metric key;
- change a field's JSON type, or a metric's unit or group;
- change a status code, or reject a request body that used to be accepted;
- stop reading cache or run files that a released version wrote.

Add instead: a new field, key or endpoint next to the old one.

`cargo test contract` checks this. Never edit `contract/v1/released/` or
`contract/v1/fixtures/released/` to make a test pass: a failure there is a
breaking change. For a compatible change, regenerate `contract/v1/current/`
with `UPDATE_CONTRACT=1 cargo test contract` and say so in the pull request.

### If a change would break compatibility

This applies even when the user asked for the change.

1. Stop before making it.
2. Tell the user exactly what would break: the endpoint, field or key, and the
   clients that read it.
3. Remind them that Sentinel should not break `/v1`, and offer a compatible
   way: keep the old field or key next to the new one, or serve the change as
   `/v2`, or deprecate it for at least one release first.
4. Make the breaking change only if the user explicitly confirms they intend
   to break compatibility. Then state the break in the pull request description
   so it reaches the release notes.

## Testing

Sentinel uses Linux-only interfaces, so `cargo test` does not build on macOS.
Run it in the container CI uses:

```bash
docker run --rm -v "$PWD":/src -w /src rust:1-bookworm cargo test --locked
```
