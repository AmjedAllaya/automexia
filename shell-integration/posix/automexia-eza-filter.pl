#!/usr/bin/env perl

# Automexia interactive eza presentation filter.
#
# eza versions before 0.19.2 cannot override icons by basename, and their
# EZA_COLORS glob rules do not override the directory kind.  Automexia still
# supports those commonly packaged versions (including Ubuntu's 0.18.x) by
# replacing only eza's known generic folder glyph immediately before a
# recognized directory basename.  Filenames and non-interactive output are
# never rewritten.

use strict;
use warnings;
use utf8;

my @folder_roles = (
    [ qr/^\.?(?:secret|secrets|private|credentials?|keys?|vault|certs?|certificates?)$/i, 0xF0250, '31' ],
    [ qr/^\.?(?:config|configs|configuration|settings|etc|profiles?)$/i,                 0xF107F, '33' ],
    [ qr/^\.?(?:logs?|logfiles?|traces?|telemetry)$/i,                                 0xF0C82, '93' ],
    [ qr/^(?:apps?|src|source|lib|libs|librio(?:-wasm)?|rio-.+|corcovado|sugarloaf|teletypewriter)$/i, 0xF19F6, '36' ],
    [ qr/^(?:docs?|documentation|guides?|wiki|examples?)$/i,                            0xF10B7, '32' ],
    [ qr/^(?:tests?|specs?|__tests__|fixtures?|mocks?|fuzz|benches?|benchmarks?)$/i,      0xF197E, '35' ],
    [ qr/^(?:target|build|dist|out|output|release|debug|artifacts?|coverage|changes)$/i,  0xF0D0B, '91' ],
    [ qr/^(?:assets?|public|static|media|images?|icons?|fonts?|resources?)$/i,            0xF024F, '95' ],
    [ qr/^\.?(?:cargo|node_modules|vendor|vendors|packages?|deps?|dependencies)$/i,      0xF0253, '94' ],
    [ qr/^\.?(?:git|github|gitlab)$/i,                                                   0xE5FB, '35' ],
    [ qr/^(?:bin|scripts?|tools?|shell-integration|ci)$/i,                               0xF19FC, '96' ],
    [ qr/^(?:data|db|database|storage|migrations?|schemas?)$/i,                          0xF12E3, '34' ],
    [ qr/^\.?(?:cache|tmp|temp|sessions?|backups?)$/i,                                  0xF0ABA, '90' ],
    [ qr/^(?:infra|infrastructure|terraform|k8s|kubernetes|helm|docker|cloud)$/i,          0xF0870, '94' ],
    [ qr/^(?:packaging|package)$/i,                                                       0xF06EB, '33' ],
);

my $csi = qr/\e\[[0-9;]*m/;
my $generic_folder = qr/[\x{E5FF}\x{F07B}\x{F024B}]/;

while (my $line = <STDIN>) {
    # eza emits one generic folder glyph, a space, optional ANSI styling, and
    # the literal basename.  Replacing the one-cell glyph with another
    # one-cell glyph preserves grid/long/tree alignment and copyable names.
    $line =~ s{
        (?:$csi)* $generic_folder [ ] (?:$csi)*
        ([^\e\r\n]+?)
        (?=(?:$csi)*(?:[/\\])?(?:[ ]{2,}|\r?$))
    }{
        my $original = $&;
        my $name = $1;
        my ($role) = grep { $name =~ $_->[0] } @folder_roles;
        if ($role) {
            "\e[$role->[2]m" . chr($role->[1]) . " \e[1m" . $name;
        } else {
            $original;
        }
    }gex;
    print $line;
}
