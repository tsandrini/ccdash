// The installed app: the service worker (shell cache, push), the
// deferred install prompt and this device's push subscription.

import { browser, dev } from '$app/env';
import { access } from './access.svelte';
import { subscribePush, unsubscribePush } from './api';
import { token } from './api/client';
import { atDesk, subscribeRefused } from './notify';

/** Chromium's deferred install prompt. */
type InstallPrompt = Event & { prompt: () => Promise<void>; userChoice: Promise<unknown> };

class Pwa {
	installPrompt = $state<InstallPrompt | null>(null);
	/** Counts the times the hub took this device's subscription anew: what
	 * the hub holds of it may have changed (where the device stands). */
	synced = $state(0);

	get installed(): boolean {
		return browser && matchMedia('(display-mode: standalone)').matches;
	}

	get pushSupported(): boolean {
		return (
			browser && 'serviceWorker' in navigator && 'PushManager' in window && 'Notification' in window
		);
	}

	/** Captures the install prompt and registers the worker (built app only). */
	async start(onSession: (id: string) => void) {
		addEventListener('beforeinstallprompt', (event) => {
			event.preventDefault();
			this.installPrompt = event as InstallPrompt;
		});
		if (!('serviceWorker' in navigator)) return;
		navigator.serviceWorker.addEventListener('message', (event) => {
			if (event.data?.type === 'session' && event.data.id) onSession(event.data.id);
		});
		if (dev) return;
		try {
			await navigator.serviceWorker.register('/service-worker.js');
		} catch (e) {
			console.warn('service worker:', e);
			return;
		}
		this.syncSubscription();
	}

	async install() {
		if (!this.installPrompt) return;
		this.installPrompt.prompt();
		await this.installPrompt.userChoice;
		this.installPrompt = null;
	}

	/** Re-sends this device's subscription, so a renewed endpoint reaches
	 * the hub; nothing for a token that manages no notifications. */
	async syncSubscription() {
		if (!this.pushSupported || !token()) return;
		try {
			await access.load();
			if (!access.can('push:manage')) return;
			const sub = await this.subscription();
			if (!sub) return;
			await subscribePush(sub.toJSON(), guess());
			this.synced += 1;
		} catch {
			// best effort
		}
	}

	async subscription(): Promise<PushSubscription | null> {
		if (!this.pushSupported) return null;
		const registration = await navigator.serviceWorker.ready;
		return registration.pushManager.getSubscription();
	}

	async enablePush(key: string): Promise<PushSubscription> {
		if ((await Notification.requestPermission()) !== 'granted')
			throw new Error('Notification permission was not granted.');
		const registration = await navigator.serviceWorker.ready;
		let sub: PushSubscription;
		try {
			sub = await registration.pushManager.subscribe({
				userVisibleOnly: true,
				applicationServerKey: keyBytes(key)
			});
		} catch (e) {
			throw new Error(subscribeRefused(e), { cause: e });
		}
		await subscribePush(sub.toJSON(), guess());
		return sub;
	}

	async disablePush(sub: PushSubscription) {
		await unsubscribePush(sub.endpoint);
		await sub.unsubscribe();
	}
}

/** Whether this browser looks like one on a computer at a desk. */
const guess = () =>
	atDesk({
		userAgent: navigator.userAgent,
		mobile: (navigator as Navigator & { userAgentData?: { mobile?: boolean } }).userAgentData
			?.mobile,
		touchPoints: navigator.maxTouchPoints
	});

/** `applicationServerKey` from the hub's base64url VAPID public key. */
const keyBytes = (b64: string) =>
	Uint8Array.from(atob(b64.replace(/-/g, '+').replace(/_/g, '/')), (c) => c.charCodeAt(0));

export const pwa = new Pwa();
