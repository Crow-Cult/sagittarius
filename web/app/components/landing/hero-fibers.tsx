"use client"

import { useTheme } from "next-themes"

import GhostFibers from "./ghost-fibers"

/**
 * Ice fibers behind the hero, in Deep Ocean & Ice (D-201). Dark draws ice
 * light in the water; light draws ocean ink, because ice blue on the light
 * background does not hold. Decorative only.
 */
export function HeroFibers() {
  const { resolvedTheme } = useTheme()
  const light = resolvedTheme === "light"

  return (
    <GhostFibers
      glowColor={light ? "#0A6383" : "#78D7F5"}
      secondaryColor={light ? "#071820" : "#0A6383"}
      lineColor={light ? "#102A35" : "#EAF7FA"}
      lightMode={light}
      gradient="depth"
      layers={3}
      waves={2.5}
      twist={1}
      volume={1.5}
      spread={1}
      scale={0.8}
      rotation={45}
      perspective={0.2}
      fiberStyle="dots"
      threads={100}
      density={0.3}
      thickness={3}
      tips={1}
      foldGlow={1}
      speed={0.5}
      flow={0.05}
      rollSpeed={1}
      depthOfField={1}
      focusDepth={0}
      particles={0.55}
      sparkle={0.5}
      glow={2}
      brightness={2}
      vignette={0}
      grain={0}
      hoverEffect="focus"
      mouseStrength={1.25}
      mouseInteraction
      pulseOnClick
      intro
    />
  )
}
