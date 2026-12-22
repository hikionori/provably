    let O : Ordered {0, 0} ℚ_ring = record {
      ◌≤◌ = Rat.◌≤◌;
      ◌<◌ = λ x y. ¬ (Rat.◌≤◌ y x);
      le_trans = RatLaws.≤_trans;
      le_antisymm = RatLaws.≤_antisymm;
      le_of_lt = λ x y. RatLaws.total y x;
      not_le_of_lt = λ x y h. h;
      lt_of_not_le = λ x y h. h;
      le_of_not_lt = RatLaws.stable;
      add-le-add_right = RatLaws.add_mono;
      mul_nonneg = RatLaws.mul_nonneg;
      mul_pos = RatLaws.mul-pos;
      zero_lt_one = λ h. omega (RatLaws.nat_reflects 1 0 h);
    } in

    let L : Linear {0, 0} Rat.ℚ = of_ring ℚ_ring O in
