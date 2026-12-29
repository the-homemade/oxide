# Release workflow patch for the updater (PR #19)

`release-workflow-updates.patch` adds signed `update-manifest.json` generation
and Ed25519 signing to `.github/workflows/release.yml`.

It must be rebased onto installer PR #20 before it is applied. PR #20 changes
`release.yml`, including the publish step, which now passes
`--prerelease --latest=false` for betas. This patch replaces the
`gh release create` step and does not include those flags, so rebasing must keep
them. It is intentionally not applied yet and will be applied after #20 merges.

The signed `channel` uses the same beta rule as #20: beta when the tag has a
prerelease id (`-`) or the annotated tag message contains "beta".
`scripts/release-channel.sh` implements that rule, and a unit test checks it
against `manifest::release_channel_for_tag`. The patch calls that script, so the
checkout step added for tag notes must stay.

`expires` is set to 180 days after publishing.
