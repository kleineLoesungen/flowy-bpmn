// Keeps the gateway-only routes out of the API reference for users: every
// path under /internal and the tag "internal". The gateway never routes them.
module.exports = {
  id: 'flowy',
  decorators: {
    oas3: {
      'without-internal': () => ({
        Root: {
          leave(root) {
            root.paths = Object.fromEntries(
              Object.entries(root.paths ?? {}).filter(
                ([path]) => path !== '/internal' && !path.startsWith('/internal/'),
              ),
            );
            root.tags = (root.tags ?? []).filter((tag) => tag.name !== 'internal');
          },
        },
      }),
    },
  },
};
