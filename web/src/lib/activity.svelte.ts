// The one activity of the app: what the user waits for (every request the
// API client makes unless it is a `background` one, every navigation) and
// whether the line at the top (`ActivityBar`) shows it.
import { Activity } from './activity';

class Shown {
	visible = $state(false);
}

/** Whether the line is up. */
export const activityShown = new Shown();

export const activity = new Activity((visible) => (activityShown.visible = visible));
