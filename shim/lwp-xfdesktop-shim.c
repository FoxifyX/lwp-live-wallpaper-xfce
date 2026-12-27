/*
 * lwp-xfdesktop-shim: LD_PRELOAD helper for xfdesktop 4.20.x
 *
 * Stock xfdesktop 4.20.x creates its desktop window with a 24-bit visual,
 * so its "transparent" backdrop color-style renders opaque and hides any
 * live-wallpaper window rendered underneath. This shim gives the desktop
 * window an RGBA visual + app-paintable flag while keeping it a DESKTOP
 * window. Combined with xfconf color-style=3 / image-style=0, the desktop
 * becomes see-through to the lwp wallpaper window beneath it, while icons,
 * desktop menu and everything else keep working.
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <gtk/gtk.h>

typedef void (*set_type_hint_fn)(GtkWindow *, GdkWindowTypeHint);

void gtk_window_set_type_hint(GtkWindow *window, GdkWindowTypeHint hint)
{
    static set_type_hint_fn real_fn = NULL;
    if (real_fn == NULL)
        real_fn = (set_type_hint_fn)dlsym(RTLD_NEXT, "gtk_window_set_type_hint");

    if (window != NULL && hint == GDK_WINDOW_TYPE_HINT_DESKTOP) {
        GdkScreen *screen = gtk_widget_get_screen(GTK_WIDGET(window));
        if (screen != NULL) {
            GdkVisual *visual = gdk_screen_get_rgba_visual(screen);
            if (visual != NULL)
                gtk_widget_set_visual(GTK_WIDGET(window), visual);
        }
        gtk_widget_set_app_paintable(GTK_WIDGET(window), TRUE);
    }

    if (real_fn != NULL)
        real_fn(window, hint);
}
