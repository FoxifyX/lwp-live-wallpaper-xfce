PREFIX ?= $(HOME)/.local
BINDIR := $(PREFIX)/bin
LIBDIR := $(PREFIX)/lib/live-wallpaper
CARGO ?= cargo
CC ?= gcc
PKG_CONFIG ?= pkg-config
GTK_CFLAGS := $(shell $(PKG_CONFIG) --cflags gtk+-3.0)
GTK_LIBS := $(shell $(PKG_CONFIG) --libs gtk+-3.0)

.PHONY: all release shim install uninstall clean

all: release shim

release:
	$(CARGO) build --release

shim: shim/liblwp-xfdesktop-shim.so

shim/liblwp-xfdesktop-shim.so: shim/lwp-xfdesktop-shim.c
	$(CC) -O2 -Wall -Wextra -fPIC -shared $(GTK_CFLAGS) -o $@ $< $(GTK_LIBS) -ldl

install: release shim
	install -d $(DESTDIR)$(BINDIR) $(DESTDIR)$(LIBDIR)
	install -m 755 target/release/lwp $(DESTDIR)$(BINDIR)/lwp
	install -m 755 target/release/lwp-gui $(DESTDIR)$(BINDIR)/lwp-gui
	install -m 644 shim/liblwp-xfdesktop-shim.so $(DESTDIR)$(LIBDIR)/liblwp-xfdesktop-shim.so
	$(DESTDIR)$(BINDIR)/lwp install

uninstall:
	-$(DESTDIR)$(BINDIR)/lwp uninstall
	rm -f $(DESTDIR)$(BINDIR)/lwp $(DESTDIR)$(BINDIR)/lwp-gui $(DESTDIR)$(LIBDIR)/liblwp-xfdesktop-shim.so
	-rmdir $(DESTDIR)$(LIBDIR)

clean:
	$(CARGO) clean
	rm -f shim/liblwp-xfdesktop-shim.so
