// Medipulator's window manager helper. Wayland apps can't move their own
// windows, so:
// * The studio ("medipulator") grows from just the bubble into its panel and
//   back. Wayland windows grow from their top-left corner, which would make
//   the bubble jump; this keeps the window's centre (the bubble) still, and
//   keeps the whole window on screen.
// * The progress bubble ("medipulator-bubble") goes to the bottom-right
//   corner, above other windows, on every workspace.
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

const STUDIO = 'medipulator';
const BUBBLE = 'medipulator-bubble';
const CORNER_MARGIN = 24;

export default class MedipulatorExtension extends Extension {
    enable() {
        this._signals = [];
        this._created = global.display.connect('window-created', (_, win) => this._watch(win));
        for (const actor of global.get_window_actors())
            this._watch(actor.meta_window);
    }

    disable() {
        if (this._created)
            global.display.disconnect(this._created);
        this._created = 0;
        for (const [win, id] of this._signals) {
            try {
                win.disconnect(id);
            } catch (_) {
                // The window has gone.
            }
        }
        this._signals = [];
    }

    _connect(win, signal, fn) {
        this._signals.push([win, win.connect(signal, fn)]);
    }

    _watch(win) {
        if (win.get_wm_class()) {
            this._handle(win);
            return;
        }
        // The app id can arrive just after the window does.
        const id = win.connect('notify::wm-class', () => {
            win.disconnect(id);
            this._handle(win);
        });
    }

    _handle(win) {
        const cls = win.get_wm_class();
        if (cls === STUDIO)
            this._keepCentre(win);
        else if (cls === BUBBLE)
            this._corner(win);
    }

    _corner(win) {
        win.make_above();
        win.stick();
        const place = () => {
            const area = win.get_work_area_current_monitor();
            const r = win.get_frame_rect();
            win.move_frame(true, area.x + area.width - r.width - CORNER_MARGIN,
                area.y + area.height - r.height - CORNER_MARGIN);
        };
        place();
        // Again once it has its real size.
        const id = win.connect('size-changed', () => {
            win.disconnect(id);
            place();
        });
    }

    _keepCentre(win) {
        let last = win.get_frame_rect();
        let moving = false;
        this._connect(win, 'position-changed', () => {
            if (!moving)
                last = win.get_frame_rect();
        });
        this._connect(win, 'size-changed', () => {
            const now = win.get_frame_rect();
            if (now.width === last.width && now.height === last.height) {
                last = now;
                return;
            }
            let x = Math.round(last.x + (last.width - now.width) / 2);
            let y = Math.round(last.y + (last.height - now.height) / 2);
            // Grown past the screen's edge: nudge it back on.
            const area = win.get_work_area_current_monitor();
            x = Math.max(area.x, Math.min(x, area.x + area.width - now.width));
            y = Math.max(area.y, Math.min(y, area.y + area.height - now.height));
            moving = true;
            win.move_frame(true, x, y);
            moving = false;
            last = win.get_frame_rect();
        });
    }
}
