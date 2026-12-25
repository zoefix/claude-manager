#!/usr/bin/perl
# Plays Claude Code in a chat's terminal in the fake build, as `SCRIPTED_CLAUDE`: for the tests and
# for conversations played from a folder (`CM_FAKE_CHATS`, see mod.rs). Each run keeps its pid
# (`claude-N.pid`), its arguments (`claude-N.args`), its `CLAUDE_CONFIG_DIR` (`claude-N.place`) and every byte typed (`claude-N.input`) in the
# folder below, and draws a prompt box with the permission mode's footer: Shift+Tab moves the mode,
# a paste goes into the box (an image's path as `[Image #N]`), Enter sends it (`/model` opens
# the model dialog), Esc closes the dialog, and arrow keys do nothing (a screen the test draws
# answers them). Files the test drops into `screen-N/` are printed
# as they are, but `<name>.flood` prints as many MiB of lines as it says, then `FLOOD-DONE`.
# Asked what it offers (`initialize`), it answers with the models of `models.json`, once
# `models.hold` is gone, and keeps how it was asked in `asked`, a line each; without
# `models.json` it ends at once, as a Claude Code that knows no such request.
# `claude-N.exit` ends it, and `claude-N.kill` makes it kill itself by its own pid. Started while
# `claude-N.stubborn` exists, it ignores its terminal's hangup, as a program slow to end on it.
# Its terminal's size goes to `claude-N.size` as `<cols> <rows>`, a line at the start and one on
# every resize; on a resize it clears the screen and draws it again for the new width, as Claude
# Code does, with a first line that names the size (`size 44x30`).
use strict;
use warnings;
use IO::Handle;
use IO::Select;
use JSON::PP;

my $dir = '__CTL__';
STDOUT->autoflush(1);
offer() if grep { $_ eq 'stream-json' } @ARGV;
my $run = 1;
# Several may start at once: each claims its number with a folder only one can make.
$run += 1 while -e "$dir/claude-$run.args" || !mkdir("$dir/claim-$run");
$SIG{HUP} = 'IGNORE' if -e "$dir/claude-$run.stubborn";
open(my $pid, '>', "$dir/claude-$run.pid") or die;
print $pid "$$\n";
close $pid;
open(my $place, '>', "$dir/claude-$run.place") or die;
print $place ($ENV{CLAUDE_CONFIG_DIR} // '');
close $place;
mkdir "$dir/screen-$run";
system('stty raw -echo 2>/dev/null');
# Whoever waits for this one waits for its arguments, so they come last: an Enter pressed while the
# terminal is not raw yet would reach it as a line feed.
open(my $args, '>', "$dir/claude-$run.args.tmp") or die;
print $args encode_json(\@ARGV);
close $args;
rename("$dir/claude-$run.args.tmp", "$dir/claude-$run.args");

# Asked on a stream of JSON what it offers, it is no run: it notes how it was asked and says it.
sub offer {
    my @said = <STDIN>;
    my %asked = (args => \@ARGV, place => $ENV{CLAUDE_CONFIG_DIR} // '', input => join('', @said));
    open(my $out, '>>', "$dir/asked") or die;
    syswrite($out, encode_json(\%asked) . "\n");
    close $out;
    select(undef, undef, undef, 0.02) while -e "$dir/models.hold";
    open(my $in, '<', "$dir/models.json") or exit 1;
    my $models = decode_json(do { local $/; <$in> });
    my $id = decode_json($said[0])->{request_id};
    my %answer = (subtype => 'success', request_id => $id, response => {models => $models});
    print encode_json({type => 'control_response', response => \%answer}) . "\n";
    exit 0;
}

my ($cols, $rows) = (80, 24);
my $is_resized = 0;
$SIG{WINCH} = sub { $is_resized = 1 };

sub measure {
    my $size = `stty size 2>/dev/null` // '';
    ($rows, $cols) = ($1, $2) if $size =~ /^(\d+) (\d+)/;
    open(my $out, '>>', "$dir/claude-$run.size") or die;
    print $out "$cols $rows\n";
    close $out;
}
measure();

my @cycle = ('default', 'acceptEdits', 'plan', 'auto');
my %footer = (
    default => '? for shortcuts',
    acceptEdits => "\x{23f5}\x{23f5} accept edits on (shift+tab to cycle)",
    plan => "\x{23f8} plan mode on (shift+tab to cycle)",
    auto => "\x{23f5}\x{23f5} auto mode on (shift+tab to cycle)",
    dontAsk => "\x{23f5}\x{23f5} don't ask on (shift+tab to cycle)",
);
my $mode = 'default';
for my $index (0 .. $#ARGV - 1) {
    $mode = $ARGV[$index + 1] if $ARGV[$index] eq '--permission-mode';
}
my $box = '';
my $is_dialog = 0;
my $images = 0;
binmode STDOUT, ':utf8';

sub rule {
    return "\x{2500}" x ($cols < 40 ? $cols : 40);
}

sub prompt {
    my $rule = rule();
    return "$rule\r\n\x{276f} $box\r\n$rule\r\n  $footer{$mode}";
}

sub draw {
    print "\e[H\e[2J" . prompt();
}

sub dialog_text {
    return "\x{276f} /model\r\n\r\n Select model\r\n"
      . " Switch between Claude models. Your pick becomes the default for new sessions.\r\n\r\n"
      . " \x{276f} 1. Default (recommended) \x{2714}  Use the default model (currently Opus 5.5)\r\n"
      . "   2. Opus                     Opus 5.5 \x{b7} Best for everyday, complex tasks\r\n"
      . "   3. Sonnet                   Sonnet 5.5 \x{b7} Efficient for routine tasks\r\n\r\n"
      . " Enter to set as default \x{b7} s to set this session only \x{b7} Esc to cancel";
}

sub dialog {
    print "\e[H\e[2J" . dialog_text();
}

# Claude Code's answer to a resize: everything again, at the new width.
sub redraw {
    my $shown = $is_dialog ? dialog_text() : prompt();
    print "\e[2J\e[Hsize ${cols}x${rows}\r\n$shown";
}

sub keep {
    open(my $out, '>>:raw', "$dir/claude-$run.input") or die;
    print $out $_[0];
    close $out;
}

sub flood {
    my ($mib) = @_;
    my $line = ("x" x 70) . "\r\n";
    my $chunk = $line x 900;
    my $left = $mib * 1024 * 1024;
    while ($left > 0) {
        print $chunk;
        $left -= length $chunk;
    }
    print "FLOOD-DONE\r\n";
}

draw();
my $select = IO::Select->new(\*STDIN);
my $typed = '';
while (1) {
    kill 'KILL', $$ if -e "$dir/claude-$run.kill";
    if (-e "$dir/claude-$run.exit") {
        my $code = do { open(my $in, '<', "$dir/claude-$run.exit"); local $/; <$in> } // 0;
        exit($code + 0);
    }
    if ($is_resized) {
        $is_resized = 0;
        measure();
        redraw();
    }
    if ($select->can_read(0.02)) {
        my $read = sysread(STDIN, my $chunk, 65536);
        # A resize may cut a read short; it is read again next time round.
        next if !defined $read && $!{EINTR};
        exit 0 if !$read;
        keep($chunk);
        $typed .= $chunk;
    }
    while (length $typed) {
        if ($typed =~ s/^\e\[200~(.*?)\e\[201~//s) {
            my $pasted = $1;
            if ($pasted =~ m{^/fake/images/[^/ ]+$}) {
                $images += 1;
                $box .= "[Image #$images] ";
            } else {
                $box .= $pasted;
            }
            draw() if !$is_dialog;
        } elsif ($typed =~ s/^\e\[Z//) {
            my ($at) = grep { $cycle[$_] eq $mode } 0 .. $#cycle;
            $mode = $cycle[(($at // 0) + 1) % @cycle];
            draw();
        } elsif ($typed =~ s/^\r//) {
            if ($box =~ /^\/model\s*$/) {
                $is_dialog = 1;
                dialog();
            } else {
                print "\r\n> $box\r\n";
                draw();
            }
            $box = '';
        } elsif ($typed =~ s/^\e\[[AB]//) {
            # An arrow key: a dialog the test draws moves its cursor; nothing else does.
        } elsif ($typed =~ /^\e\[20/ && length $typed < 6) {
            last;
        } elsif ($typed =~ s/^\e//) {
            $is_dialog = 0;
            draw();
        } else {
            $typed =~ s/^.//s;
        }
    }
    opendir(my $screens, "$dir/screen-$run") or next;
    my @names = sort grep { !/^\./ && !/\.tmp$/ } readdir $screens;
    closedir $screens;
    for my $name (@names) {
        my $path = "$dir/screen-$run/$name";
        my $text = do { open(my $in, '<:raw', $path); local $/; <$in> };
        unlink $path;
        next if !defined $text;
        if ($name =~ /\.flood$/) {
            binmode STDOUT, ':raw';
            flood($text + 0);
            binmode STDOUT, ':utf8';
        } else {
            binmode STDOUT, ':raw';
            print $text;
            binmode STDOUT, ':utf8';
        }
    }
}
