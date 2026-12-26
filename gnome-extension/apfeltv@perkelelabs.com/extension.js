import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

// Thin hot-reloadable loader shim: GNOME Shell caches `extension.js` for the whole session, so
// the real code lives in `impl.js` and is imported with a cache-busting query string.
export default class ApfelTVExtension extends Extension {
    enable() {
        this._epoch = (this._epoch || 0) + 1;
        const epoch = this._epoch;

        import(`./impl.js?v=${Date.now()}_${epoch}`)
            .then(mod => {
                if (this._epoch !== epoch)
                    return;
                this._runtime = new mod.ApfelTVRuntime();
                this._runtime.enable();
            })
            .catch(err => console.error('apfeltv: failed to load impl.js', err));
    }

    disable() {
        this._epoch = (this._epoch || 0) + 1;
        this._runtime?.disable();
        this._runtime = null;
    }
}
