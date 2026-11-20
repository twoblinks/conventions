# starship settings for each kind of machine. Pure: no pkgs.
#
# One line of context, then the input line:
#
#   [network] [vm] [linux] user@host  ~/src/repo  ⎇ main !  ❄ dev  ⧗ 14s  ✘ 101      21:06:29 +02:00
#   ❯
#
# In a jj workspace (the `jj` configs) the closest bookmark and the change
# instead of git's branch: `⎇ feat* jj kmqr Fix the parser`, see init.sh.
#
# The symbols say what the machine is and where it runs; their colour says
# where it runs ([name] stands for a glyph of `symbols`). Details are
# dimmed, failures red. Root gets # for ❯ and no user name.
{ lib }:
rec {
  # Nerd Font glyphs (Material Design Icons).
  symbols = {
    apple = "󰀵"; # md-apple, U+F0035
    linux = "󰌽"; # md-linux, U+F033D
    vm = "󰆦"; # md-cube, U+F01A6
    network = "󰛳"; # md-network, U+F06F3
    cloud = "󰅟"; # md-cloud, U+F015F
    kubernetes = "󰠳"; # md-ship_wheel, U+F0833
  };

  locations = [
    "local"
    "dedicated"
    "cloud"
  ];
  platforms = [
    "host"
    "vm"
    "pod"
  ];

  # Name of the config file (without .toml) that init.sh picks.
  name =
    {
      location,
      platform,
      root,
      jj,
    }:
    "${location}-${platform}${lib.optionalString root "-root"}${lib.optionalString jj "-jj"}";

  # All combinations, for the package.
  all = lib.cartesianProduct {
    location = locations;
    platform = platforms;
    root = [
      false
      true
    ];
    jj = [
      false
      true
    ];
  };

  settings =
    {
      macos,
      location,
      platform,
      root,
      jj,
    }:
    let
      colour =
        {
          local = if macos then "blue" else "green";
          dedicated = "yellow";
          cloud = "purple";
        }
        .${location};
      # A cloud machine is a VM anyway; the cloud says enough.
      prefix =
        lib.optional (location == "dedicated") symbols.network
        ++ lib.optional (location == "cloud") symbols.cloud
        ++ lib.optional (platform == "vm" && location != "cloud") symbols.vm
        ++ [
          (
            if platform == "pod" then
              symbols.kubernetes
            else if macos then
              symbols.apple
            else
              symbols.linux
          )
        ];
      # In a pod: cluster namespace/pod, as kubectl writes it. Elsewhere the
      # host name. The user name in front, except for root.
      where =
        lib.optionalString (!root) "$username"
        + (
          if platform == "pod" then
            "\${env_var.K8S_CLUSTER_NAME}\${env_var.K8S_NAMESPACE_NAME}\${env_var.K8S_POD_NAME}"
          else
            "$hostname"
        );
      prompt = if root then "#" else "❯";
    in
    {
      add_newline = true;
      # Each module ends with one space; the optional groups add a second one
      # in front, so groups are two spaces apart.
      format = lib.concatStrings [
        "[${lib.concatMapStrings (s: s + " ") prefix}](${colour})"
        where
        " $directory"
        # In a jj workspace git sees a detached HEAD, or the repository
        # around the workspace.
        (
          if jj then
            "( \${env_var.CONVENTIONS_JJ_BOOKMARK}\${env_var.CONVENTIONS_JJ})"
          else
            "( $git_branch$git_state$git_status)"
        )
        "( $nix_shell\${env_var.CONVENTIONS_DEV_SHELL_OFF})"
        "( $cmd_duration)"
        "( $status)"
        "$fill $time"
        "$line_break$character"
      ];

      username = {
        show_always = true;
        format = "$user@";
      };
      hostname = {
        ssh_only = false;
        format = "$hostname ";
      };
      env_var.K8S_CLUSTER_NAME.format = "$env_value ";
      env_var.K8S_NAMESPACE_NAME = {
        format = "[$env_value/]($style)";
        style = "dimmed";
      };
      env_var.K8S_POD_NAME.format = "$env_value ";

      directory = {
        # The full path; ~ for home. The repository's root in bold.
        truncation_length = 100;
        truncate_to_repo = false;
        style = "";
        before_repo_root_style = "dimmed";
        repo_root_style = "bold ${colour}";
        read_only_style = "red";
      };
      git_branch = {
        symbol = "⎇ ";
        format = "[$symbol$branch]($style) ";
        style = "dimmed";
      };
      git_state.style = "dimmed";
      # Set by init.sh.
      env_var.CONVENTIONS_JJ = {
        format = "[jj $env_value]($style) ";
        style = "dimmed";
      };
      env_var.CONVENTIONS_JJ_BOOKMARK = {
        format = "[⎇ $env_value]($style) ";
        style = "dimmed";
      };
      git_status = {
        format = "([$all_status$ahead_behind]($style) )";
        style = "dimmed";
      };

      # In a Nix dev shell (also one loaded by direnv): highlighted. Not in
      # one but one is available here (init.sh): dimmed.
      nix_shell = {
        format = "[❄ dev]($style) ";
        style = colour;
      };
      env_var.CONVENTIONS_DEV_SHELL_OFF = {
        format = "[❄ dev off]($style) ";
        style = "dimmed";
      };

      cmd_duration = {
        min_time = 1000;
        format = "[⧗ $duration]($style) ";
        style = "dimmed";
      };
      # Non-zero exit codes, with the signal name if killed by one; for
      # pipelines every exit code, as ✘ 0|1.
      status = {
        disabled = false;
        symbol = "✘ ";
        format = "[$symbol$status( $signal_name)]($style) ";
        style = "red";
        pipestatus = true;
        pipestatus_format = "[✘ $pipestatus]($style) ";
        pipestatus_segment_format = "$status";
        pipestatus_separator = "|";
      };

      fill.symbol = " ";
      # The time the prompt appeared, so when the previous command finished.
      # Computed by starship itself: no process.
      time = {
        disabled = false;
        time_format = "%H:%M:%S %:z";
        format = "[$time]($style)";
        style = "dimmed";
      };

      character = {
        success_symbol = "[${prompt}](${colour})";
        error_symbol = "[${prompt}](red)";
      };
    };
}
