- **2026-11-30 · O minificador de CSS do vite já colapsa regras idênticas adjacentes.** Na base
  anterior, remover os 9 pares do fonte não mudou um byte do bundle; agora mudou só a posição de
  uma regra. Duplicata no fonte é problema de legibilidade, não de peso.
