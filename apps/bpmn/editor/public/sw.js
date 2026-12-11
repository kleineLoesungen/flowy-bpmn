// Service worker of flowy: shows Web Push messages (ADR 13) and opens flowy
// at the message's link when one is clicked. Nothing is cached.

self.addEventListener('push', (event) => {
  let message = { title: 'flowy', body: '', url: '/' };
  try {
    message = { ...message, ...event.data.json() };
  } catch {
    // A message without JSON still shows up, with the default title.
  }
  event.waitUntil(
    self.registration.showNotification(message.title, {
      body: message.body,
      icon: '/icon-192.png',
      badge: '/badge-96.png',
      data: { url: message.url },
      tag: message.url,
    }),
  );
});

self.addEventListener('notificationclick', (event) => {
  event.notification.close();
  // Only paths inside flowy; notify never sends anything else.
  const path = String(event.notification.data?.url ?? '/');
  const url = new URL(path.startsWith('/') && !path.startsWith('//') ? path : '/', self.location.origin).href;
  event.waitUntil(
    self.clients.matchAll({ type: 'window', includeUncontrolled: true }).then((windows) => {
      const open = windows.find((client) => new URL(client.url).origin === self.location.origin);
      if (open) {
        return open.navigate(url).then((client) => (client ?? open).focus());
      }
      return self.clients.openWindow(url);
    }),
  );
});
