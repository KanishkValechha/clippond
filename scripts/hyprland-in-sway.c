// Lets Hyprland open its window inside sway, for scripts/private-desktop.sh.
// Hyprland wants version 6 of xdg_wm_base, and sway 1.12 offers version 5. All that
// 6 adds is a state that sway may leave out, so sway can offer that as well. Loaded
// into sway with LD_PRELOAD.
#define _GNU_SOURCE
#include <dlfcn.h>
#include <string.h>
#include <wayland-server-core.h>

struct wl_global *wl_global_create(struct wl_display *display, const struct wl_interface *what,
                                   int version, void *data, wl_global_bind_func_t bind) {
    __typeof__(wl_global_create) *real = dlsym(RTLD_NEXT, "wl_global_create");
    if (version == 5 && strcmp(what->name, "xdg_wm_base") == 0)
        version = 6;
    return real(display, what, version, data, bind);
}
