# Community setup

Repository settings that a maintainer changes by hand. Nothing here is applied
by CI or by a pull request.

## Turn on GitHub Discussions

You need admin permission on the repository.

1. Open the repository on GitHub and choose **Settings**.
2. In **General**, find **Features** and select **Discussions** (or choose
   **Set up discussions** and publish the welcome post).
3. Open the **Discussions** tab and check that the **Q&A**, **Ideas** and
   **Show and tell** categories exist. The forms in
   [`DISCUSSION_TEMPLATE`](DISCUSSION_TEMPLATE) are matched to categories by
   their file names (`q-a.yml`, `ideas.yml`, `show-and-tell.yml`), so keep
   those category names.
4. In the same pull request:
   - add this entry under `contact_links` in
     [`ISSUE_TEMPLATE/config.yml`](ISSUE_TEMPLATE/config.yml):

     ```yaml
       - name: Questions and ideas
         url: https://github.com/AmjedAllaya/automexia/discussions
         about: Ask a question, share an idea or show your setup.
     ```

   - replace the sentence in [`SUPPORT.md`](../SUPPORT.md) that says
     Discussions is not enabled;
   - link Discussions from the "Get involved" section of the
     [README](../README.md).

## Help newcomers find the project

- In the **About** box on the repository page, set a one-line description, the
  website address and topics such as `terminal`, `terminal-emulator`, `wsl`,
  `windows`, `linux`, `macos` and `rust`.
- In **Settings > General > Social preview**, upload a picture for link
  previews. A crop of [the README screenshot](../assets/screenshots/hero.png)
  works.
- Keep a few small, well-described issues labeled `good first issue`. The
  README and [Contributing](../CONTRIBUTING.md#your-first-contribution) point
  newcomers to that label.
- In **Settings > General**, consider **Require contributors to sign off on
  web-based commits**, so that edits made in the browser carry the sign-off that
  pull request checks require.

## Code of conduct contact

[`CODE_OF_CONDUCT.md`](../CODE_OF_CONDUCT.md) still needs a private address for
conduct reports in place of its placeholder. Use an address you are willing to
publish.
