/**
 * "Mehr → Benachrichtigungen" (ADR 13): push on this device, push for the
 * account, mail digests and a test message.
 */

import { type NotifySettings, notify } from '../../api/notify';
import { messages } from '../../messages';

export interface NotificationsUi {
  notice: HTMLElement;
  deviceState: HTMLElement;
  iosHint: HTMLElement;
  deviceToggle: HTMLButtonElement;
  pushEnabled: HTMLInputElement;
  mailOff: HTMLInputElement;
  mailDigest: HTMLInputElement;
  mailDigestLabel: HTMLElement;
  mailHint: HTMLElement;
  testButton: HTMLButtonElement;
}

/** Registers the service worker that shows push messages; harmless where unsupported. */
export function registerServiceWorker(): void {
  if ('serviceWorker' in navigator) {
    navigator.serviceWorker.register('/sw.js').catch((error: unknown) => {
      console.warn('Service worker not registered', error);
    });
  }
}

/** The VAPID key as `PushManager.subscribe` wants it. */
function keyBytes(base64url: string): Uint8Array<ArrayBuffer> {
  const base64 = base64url.replace(/-/gu, '+').replace(/_/gu, '/');
  const padded = base64 + '='.repeat((4 - (base64.length % 4)) % 4);
  return Uint8Array.from(atob(padded), (char) => char.charCodeAt(0));
}

/** iPhones and iPads get push only for web apps on the home screen (iOS 16.4+). */
function onIosOutsideHomeScreen(): boolean {
  const ios = /iPad|iPhone|iPod/u.test(navigator.userAgent);
  return ios && !window.matchMedia('(display-mode: standalone)').matches;
}

export class NotificationsPage {
  private settings: NotifySettings | undefined;
  private subscription: PushSubscription | null = null;

  constructor(
    private readonly ui: NotificationsUi,
    private readonly describeError: (error: unknown) => string,
  ) {
    ui.deviceToggle.addEventListener('click', () => void this.toggleDevice());
    ui.pushEnabled.addEventListener('change', () => void this.save());
    ui.mailOff.addEventListener('change', () => void this.save());
    ui.mailDigest.addEventListener('change', () => void this.save());
    ui.testButton.addEventListener('click', () => void this.test());
  }

  async show(): Promise<void> {
    this.ui.notice.hidden = true;
    try {
      this.settings = await notify.settings();
      this.renderSettings(this.settings);
      await this.renderDevice();
    } catch (error) {
      this.tell('error', this.describeError(error));
    }
  }

  private renderSettings(settings: NotifySettings): void {
    this.ui.pushEnabled.checked = settings.push;
    this.ui.pushEnabled.disabled = !settings.pushAvailable;
    this.ui.mailOff.checked = settings.mail === 'off';
    this.ui.mailDigest.checked = settings.mail === 'digest';
    this.ui.mailDigestLabel.textContent = messages.mailDigest(settings.digestMinutes);
    const mailPossible = settings.mailAvailable && settings.email !== null;
    this.ui.mailDigest.disabled = !mailPossible && settings.mail !== 'digest';
    this.ui.mailHint.textContent = !settings.mailAvailable
      ? messages.mailUnavailable
      : settings.email === null
        ? messages.mailNoAddress
        : messages.mailGoesTo(settings.email);
  }

  /** Whether this browser can get push, and whether it is switched on here. */
  private async renderDevice(): Promise<void> {
    const settings = this.settings;
    const supported = 'serviceWorker' in navigator && 'PushManager' in window && 'Notification' in window;
    this.ui.iosHint.hidden = !onIosOutsideHomeScreen();
    this.subscription = null;
    if (!settings?.pushAvailable) {
      this.showDevice(messages.pushServerOff, undefined);
    } else if (!supported) {
      this.showDevice(messages.pushUnsupported, undefined);
    } else if (Notification.permission === 'denied') {
      this.showDevice(messages.pushBlocked, undefined);
    } else {
      const registration = await navigator.serviceWorker.ready;
      this.subscription = await registration.pushManager.getSubscription();
      this.showDevice(
        this.subscription ? messages.pushDeviceOn : messages.pushDeviceOff,
        this.subscription ? messages.pushSwitchOff : messages.pushSwitchOn,
      );
    }
  }

  private showDevice(state: string, action: string | undefined): void {
    this.ui.deviceState.textContent = state;
    this.ui.deviceToggle.hidden = action === undefined;
    this.ui.deviceToggle.textContent = action ?? '';
    this.ui.deviceToggle.className = this.subscription ? '' : 'primary';
  }

  private async toggleDevice(): Promise<void> {
    const key = this.settings?.vapidPublicKey;
    if (!key) {
      return;
    }
    this.ui.deviceToggle.disabled = true;
    try {
      const registration = await navigator.serviceWorker.ready;
      if (this.subscription) {
        const endpoint = this.subscription.endpoint;
        await this.subscription.unsubscribe();
        await notify.removeDevice(endpoint);
        this.tell('success', messages.pushSwitchedOff);
      } else {
        if ((await Notification.requestPermission()) !== 'granted') {
          await this.renderDevice();
          return;
        }
        // A subscription for another server key cannot be reused.
        await (await registration.pushManager.getSubscription())?.unsubscribe();
        const subscription = await registration.pushManager.subscribe({
          userVisibleOnly: true,
          applicationServerKey: keyBytes(key),
        });
        await notify.addDevice(subscription.toJSON());
        this.tell('success', messages.pushSwitchedOn);
      }
      await this.renderDevice();
    } catch (error) {
      this.tell('error', this.describeError(error));
    } finally {
      this.ui.deviceToggle.disabled = false;
    }
  }

  private async save(): Promise<void> {
    try {
      this.settings = await notify.saveSettings(
        this.ui.pushEnabled.checked,
        this.ui.mailDigest.checked ? 'digest' : 'off',
      );
      this.renderSettings(this.settings);
      this.tell('success', messages.saved);
    } catch (error) {
      this.tell('error', this.describeError(error));
      if (this.settings) {
        this.renderSettings(this.settings);
      }
    }
  }

  private async test(): Promise<void> {
    try {
      await notify.sendTest();
      this.tell('success', messages.testSent);
    } catch (error) {
      this.tell('error', this.describeError(error));
    }
  }

  private tell(kind: 'success' | 'error', text: string): void {
    this.ui.notice.textContent = text;
    this.ui.notice.dataset.kind = kind;
    this.ui.notice.hidden = false;
  }
}
