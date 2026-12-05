# Add-on: property-tests

This add-on adds rules for the code to the Code part of the domain pack when the setup names it in `packs.addons`.

- Property tests over examples: state what holds for every input of a kind and let the tool draw the inputs.
- An example only for what a property cannot state: an exact message, or one known regression.
- Each behaviour proven once: two tests that fail for the same defect are one test too many.
- At the lowest level that can: a pure rule is proven on the function, and the real program is run only for what needs it, such as exit codes and the state of git.
